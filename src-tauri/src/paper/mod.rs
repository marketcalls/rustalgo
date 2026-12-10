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

pub mod fill;
pub mod funds;
pub mod netting;
pub mod rollover;
pub mod store;
pub mod validate;

use tokio::sync::{mpsc, oneshot};

use crate::clock::SharedClock;
use crate::db::journal::Journal;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::market::MarketDataHandle;
use crate::money::Paise;
use crate::types::{BookData, BookView, OrderChanges, OrderRequest, PaperAccountView, PlaceResult};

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

/// Cloneable handle to the paper engine.
#[derive(Clone)]
pub struct PaperHandle {
    tx: mpsc::UnboundedSender<PaperCommand>,
}

impl PaperHandle {
    /// Starts the actor. `market` is attached later with
    /// [`PaperHandle::attach_market`] because the market facade is created after
    /// the paper handle (books and orders need both).
    pub fn spawn(deps: PaperDeps) -> PaperHandle {
        let (tx, mut rx) = mpsc::unbounded_channel::<PaperCommand>();
        let _ = deps;
        tauri::async_runtime::spawn(async move {
            // AGENT STREAM: replace with the PaperExchange actor loop.
            while let Some(cmd) = rx.recv().await {
                let e = || AppError::not_implemented("paper engine");
                match cmd {
                    PaperCommand::Place { reply, .. }
                    | PaperCommand::Modify { reply, .. }
                    | PaperCommand::Cancel { reply, .. } => {
                        let _ = reply.send(Err(e()));
                    }
                    PaperCommand::Account { reply } | PaperCommand::Reset { reply, .. } => {
                        let _ = reply.send(Err(e()));
                    }
                    PaperCommand::Book { reply, .. } => {
                        let _ = reply.send(Err(e()));
                    }
                }
            }
        });
        PaperHandle { tx }
    }

    /// Gives the engine the market facade (tick consumer and `PaperOrder`
    /// subscriptions). Called once during setup.
    pub fn attach_market(&self, market: MarketDataHandle) {
        let _ = market;
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<AppResult<T>>) -> PaperCommand) -> AppResult<T> {
        let (reply, rx) = oneshot::channel();
        self.tx.send(make(reply)).map_err(|_| AppError::internal("The paper engine stopped. Restart the app."))?;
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
