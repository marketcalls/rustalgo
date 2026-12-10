//! PAPER engine (owner: AGENT STREAM). Spec section 9.
//!
//! `PaperExchange` is an actor that owns all paper state. Inputs:
//! - commands from [`PaperHandle`] (place, modify, cancel, reset, account, book);
//! - tick drains from a `LatestStore` consumer with windows (tokens with
//!   pending orders are subscribed in full mode with owner `PaperOrder(id)`);
//! - one-shot timers (MIS square-off per exchange, day rollover at 06:00 IST);
//! - bus events through a lossless inbox (`events::filters::paper`).
//!
//! Each change is one SQLite transaction (order, trade, position, account,
//! ledger, journal row via `db::journal::insert`); events (`OrderUpdate`,
//! `PaperCommitted`, `JournalAppended` via `Journal::announce`) are published
//! after commit. Paper orders keep being processed while the UI is in LIVE mode.

pub mod engine;
#[cfg(test)]
mod engine_tests;
pub mod fill;
pub mod funds;
pub mod netting;
pub mod rollover;
pub mod store;
pub mod validate;

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::sync::{mpsc, oneshot};

use crate::clock::SharedClock;
use crate::db::journal::Journal;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventBus, Inbox};
use crate::kite::instruments::InstrumentService;
use crate::kite::rest::KiteMarginOrderParams;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::market::latest::{Slot, TickConsumer};
use crate::market::MarketDataHandle;
use crate::money::Paise;
use crate::types::{
    BookData, BookView, InstrumentRef, MdMode, OrderChanges, OrderRequest, PaperAccountView, PlaceResult,
    SubscriptionOwner,
};

use engine::{EngineDeps, MarginSource, PaperEngine, PaperFeed};

/// Everything the paper engine needs.
#[derive(Clone)]
pub struct PaperDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub journal: Journal,
    /// LIVE API for the one-shot `POST /margins/orders` at placement.
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
}

/// Messages to the actor. Each carries a oneshot reply.
#[derive(Debug)]
pub enum PaperCommand {
    Place { request: OrderRequest, reply: oneshot::Sender<AppResult<PlaceResult>> },
    Modify { order_id: String, changes: OrderChanges, reply: oneshot::Sender<AppResult<PlaceResult>> },
    Cancel { order_id: String, reply: oneshot::Sender<AppResult<PlaceResult>> },
    Account { reply: oneshot::Sender<AppResult<PaperAccountView>> },
    Reset { capital_paise: Paise, reply: oneshot::Sender<AppResult<PaperAccountView>> },
    Book { view: BookView, reply: oneshot::Sender<AppResult<BookData>> },
}

/// Actor inbox: commands plus the one-time market attachment.
enum ActorMsg {
    Cmd(PaperCommand),
    Attach(MarketDataHandle),
}

/// Cloneable handle to the paper engine.
#[derive(Clone)]
pub struct PaperHandle {
    tx: mpsc::UnboundedSender<ActorMsg>,
}

/// Longest wait for the Kite margin check of a paper order. The paper actor
/// waits for it, so it is kept short: fills, cancels and timers queue behind it.
pub const MARGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Kite margin calls for the paper engine (LIVE API, one call per order).
/// Uses `POST /margins/basket?consider_positions=false`, so the block does not
/// depend on the user's real LIVE positions and open orders (a deliberate
/// change from `POST /margins/orders`, which nets against them).
struct KiteMargin {
    kite: KiteClient,
    session: SessionHandle,
}

impl MarginSource for KiteMargin {
    fn order_margin(&self, params: KiteMarginOrderParams) -> BoxFuture<'static, Result<Paise, String>> {
        let kite = self.kite.clone();
        let session = self.session.clone();
        Box::pin(async move {
            let auth = session
                .auth()
                .map_err(|_| "Paper orders need an active Kite session for the margin check. Log in first.".to_string())?;
            let call = kite.basket_margins(&auth, std::slice::from_ref(&params), false);
            let Ok(result) = tokio::time::timeout(MARGIN_TIMEOUT, call).await else {
                return Err("Kite did not answer the margin check within 3 seconds. Try again.".to_string());
            };
            match result {
                Ok(basket) => Ok(basket.final_margin.total),
                Err(e) => {
                    if e.is_session_dead() {
                        session.report_token_rejected(auth.generation);
                    }
                    Err(format!("Kite says: {}", e.message()))
                }
            }
        })
    }
}

/// The market facade as the paper feed.
struct MarketFeed(MarketDataHandle);

impl PaperFeed for MarketFeed {
    fn watch(&self, order_id: &str, instrument: InstrumentRef) {
        let owner = SubscriptionOwner::PaperOrder(order_id.to_string());
        if let Err(e) = self.0.subscribe_now(vec![instrument], MdMode::Full, owner) {
            tracing::warn!(order = order_id, error = %e, "paper order subscription failed");
        }
    }

    fn unwatch(&self, order_id: &str) {
        self.0.release_owner_now(&SubscriptionOwner::PaperOrder(order_id.to_string()));
    }

    fn slot(&self, token: u32) -> Option<Slot> {
        self.0.latest().get(token)
    }
}

/// Waits for ticks when a consumer is attached; never completes otherwise.
async fn ticks_changed(consumer: Option<&TickConsumer>) {
    match consumer {
        Some(c) => c.changed().await,
        None => std::future::pending().await,
    }
}

impl PaperEngine {
    /// Answers one command.
    async fn handle(&mut self, cmd: PaperCommand) {
        match cmd {
            PaperCommand::Place { request, reply } => {
                let _ = reply.send(self.place(request).await);
            }
            PaperCommand::Modify { order_id, changes, reply } => {
                let _ = reply.send(self.modify(order_id, changes).await);
            }
            PaperCommand::Cancel { order_id, reply } => {
                let _ = reply.send(self.cancel(order_id).await);
            }
            PaperCommand::Account { reply } => {
                let _ = reply.send(self.account().await);
            }
            PaperCommand::Reset { capital_paise, reply } => {
                let _ = reply.send(self.reset(capital_paise).await);
            }
            PaperCommand::Book { view, reply } => {
                let _ = reply.send(self.book(view).await);
            }
        }
    }

    async fn on_event(&mut self, event: &AppEvent) {
        match event {
            AppEvent::SessionActivated { .. } => {
                if let Err(e) = self.ensure_day().await {
                    tracing::warn!(error = %e, "paper rollover check failed");
                }
            }
            AppEvent::InstrumentsLoaded { .. } => self.on_instruments_loaded().await,
            _ => {}
        }
    }
}

/// The PaperExchange actor loop. Inputs, in priority order: commands, bus
/// events, the next one-shot timer (rollover or square-off), tick drains.
async fn run_actor(deps: EngineDeps, mut rx: mpsc::UnboundedReceiver<ActorMsg>, mut inbox: Inbox) {
    let clock = deps.clock.clone();
    let mut engine = match PaperEngine::load(deps).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(error = %e, "the paper engine could not start");
            while let Some(msg) = rx.recv().await {
                if let ActorMsg::Cmd(cmd) = msg {
                    fail(cmd, &e);
                }
            }
            return;
        }
    };
    // Catch up on a square-off whose time passed while the app was closed.
    engine.on_timer().await;
    let mut consumer: Option<TickConsumer> = None;
    loop {
        let now = clock.now_utc_ms();
        let wait = (engine.next_timer_ms(now) - now).max(0) as u64;
        // One-shot timer to the next scheduled moment; re-armed after it fires.
        let timer = tokio::time::sleep(Duration::from_millis(wait));
        tokio::select! {
            biased;
            msg = rx.recv() => match msg {
                None => break,
                Some(ActorMsg::Attach(market)) => {
                    if consumer.is_none() {
                        consumer = Some(market.latest().register("paper", true));
                        engine.attach_feed(Arc::new(MarketFeed(market)));
                    }
                }
                Some(ActorMsg::Cmd(cmd)) => {
                    engine.handle(cmd).await;
                    // Prices seen before an order was accepted (for example while
                    // the margin call was in flight) must not trigger it.
                    let resets = engine.take_window_resets();
                    if let Some(c) = consumer.as_ref() {
                        for token in resets {
                            c.reset_window(token);
                        }
                    }
                }
            },
            Some(env) = inbox.recv() => engine.on_event(&env.event).await,
            _ = timer => engine.on_timer().await,
            _ = ticks_changed(consumer.as_ref()) => {
                if let Some(c) = consumer.as_ref() {
                    let drained = c.drain();
                    engine.on_ticks(drained).await;
                }
            }
        }
    }
}

fn fail(cmd: PaperCommand, e: &AppError) {
    let err = || AppError::internal("The paper engine could not start. Restart the app.").with_detail(e.message.clone());
    match cmd {
        PaperCommand::Place { reply, .. } | PaperCommand::Modify { reply, .. } | PaperCommand::Cancel { reply, .. } => {
            let _ = reply.send(Err(err()));
        }
        PaperCommand::Account { reply } | PaperCommand::Reset { reply, .. } => {
            let _ = reply.send(Err(err()));
        }
        PaperCommand::Book { reply, .. } => {
            let _ = reply.send(Err(err()));
        }
    }
}

impl PaperHandle {
    /// Starts the actor. `market` is attached later with
    /// [`PaperHandle::attach_market`] because the market facade is created after
    /// the paper handle (books and orders need both).
    pub fn spawn(deps: PaperDeps) -> PaperHandle {
        let (tx, rx) = mpsc::unbounded_channel::<ActorMsg>();
        // The inbox exists before anything can publish a session or instruments event.
        let inbox = deps.bus.inbox("paper", crate::events::filters::paper);
        let edeps = EngineDeps {
            db: deps.db.clone(),
            bus: deps.bus.clone(),
            clock: deps.clock.clone(),
            journal: deps.journal.clone(),
            index: deps.instruments.index_handle(),
            margin: Arc::new(KiteMargin { kite: deps.kite.clone(), session: deps.session.clone() }),
        };
        tauri::async_runtime::spawn(run_actor(edeps, rx, inbox));
        PaperHandle { tx }
    }

    /// Gives the engine the market facade (tick consumer and `PaperOrder`
    /// subscriptions). Called once during setup.
    pub fn attach_market(&self, market: MarketDataHandle) {
        let _ = self.tx.send(ActorMsg::Attach(market));
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<AppResult<T>>) -> PaperCommand) -> AppResult<T> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorMsg::Cmd(make(reply))).map_err(|_| AppError::internal("The paper engine stopped. Restart the app."))?;
        rx.await.map_err(|_| AppError::internal("The paper engine stopped. Restart the app."))?
    }

    /// Validates and accepts (or stores as REJECTED) a paper order.
    pub async fn place(&self, request: OrderRequest) -> AppResult<PlaceResult> {
        self.ask(|reply| PaperCommand::Place { request, reply }).await
    }

    /// Modifies a working paper order (at most 25 modifications).
    pub async fn modify(&self, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        self.ask(|reply| PaperCommand::Modify { order_id, changes, reply }).await
    }

    /// Cancels a working paper order and releases its margin block.
    pub async fn cancel(&self, order_id: String) -> AppResult<PlaceResult> {
        self.ask(|reply| PaperCommand::Cancel { order_id, reply }).await
    }

    /// Paper account with the funds identity applied.
    pub async fn account(&self) -> AppResult<PaperAccountView> {
        self.ask(|reply| PaperCommand::Account { reply }).await
    }

    /// Resets the account in one transaction (increments `account_epoch`).
    pub async fn reset(&self, capital_paise: Paise) -> AppResult<PaperAccountView> {
        self.ask(|reply| PaperCommand::Reset { capital_paise, reply }).await
    }

    /// PAPER book data for one view (the PAPER books source).
    pub async fn book(&self, view: BookView) -> AppResult<BookData> {
        self.ask(|reply| PaperCommand::Book { view, reply }).await
    }
}
