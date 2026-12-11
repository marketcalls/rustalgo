//! Realtime market data (owner: AGENT STREAM). Spec section 6.
//!
//! `MarketDataHandle` is the facade used by commands and other modules:
//! - subscriptions with owners (`SubscriptionBook`), forwarded to the WebSocket
//!   supervisor (`kite::ticker`);
//! - the conflated `LatestStore` and its consumers (UI ticks, paper fills,
//!   positions MTM);
//! - feed status (`MdStatus`, published as `md:status`);
//! - one-shot REST reads on demand: quotes, LTP, history.
//!
//! The supervisor connects on `SessionActivated`, disconnects on
//! `SessionEnded`, and re-resolves tokens on `InstrumentsLoaded` (lossless
//! inbox with `events::filters::market`).

pub mod history;
pub mod latest;
pub mod subscriptions;
pub mod ui_ticks;

use std::sync::Arc;

use parking_lot::Mutex;

use crate::clock::{format_ist_datetime, parse_ist_datetime, SharedClock};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventBus};
use crate::kite::client::WS_URL;
use crate::kite::instruments::InstrumentService;
use crate::kite::parser::segments;
use crate::kite::session::SessionHandle;
use crate::kite::ticker::{self, FeedStatus, TickerCommand, TickerDeps, TickerHandle};
use crate::kite::{KiteAuth, KiteClient, KiteError};
use crate::symbols::InstrumentRecord;
use crate::types::{
    Candle, ChartBars, HistoryInterval, InstrumentRef, LtpView, MdMode, MdStatus, QuoteView, SubscriptionOwner,
    SubscriptionView, TickView,
};

use latest::LatestStore;
use subscriptions::{Change, SubscriptionBook, MAX_TOKENS};

/// Kite's limit of instruments per `GET /quote` call (spec section 6).
pub const MAX_QUOTE_ITEMS: usize = 500;

/// Everything the market data service needs.
#[derive(Clone)]
pub struct MarketDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
}

struct Inner {
    deps: MarketDeps,
    latest: Arc<LatestStore>,
    status: Arc<FeedStatus>,
    subs: Arc<Mutex<SubscriptionBook>>,
    ticker: TickerHandle,
}

/// Cloneable facade over the feed.
#[derive(Clone)]
pub struct MarketDataHandle {
    inner: Arc<Inner>,
}

/// True for currency segments, which Phase 1 does not stream.
fn is_currency_token(token: u32) -> bool {
    let seg = (token & 0xff) as u8;
    seg == segments::NSE_CD || seg == segments::BSE_CD
}

/// True when `owner` belongs to the window `label` (charts spec 4.2): its own
/// `ChartView` panes, plus the `Watchlist` owner for the main window.
pub fn is_window_owner(owner: &SubscriptionOwner, label: &str) -> bool {
    match owner {
        SubscriptionOwner::ChartView(cv) => cv.window == label,
        SubscriptionOwner::Watchlist => label == "main",
        _ => false,
    }
}

impl MarketDataHandle {
    /// Creates the facade and starts the supervisor, the event listener and the
    /// UI tick emitter.
    pub fn spawn(deps: MarketDeps) -> MarketDataHandle {
        let (ticker_handle, rx) = TickerHandle::channel();
        let subs = Arc::new(Mutex::new(SubscriptionBook::new()));
        let latest = LatestStore::new();
        let status = FeedStatus::new(deps.bus.clone());
        let handle = MarketDataHandle {
            inner: Arc::new(Inner { deps, latest, status, subs, ticker: ticker_handle }),
        };
        let d = &handle.inner.deps;

        let desired_subs = handle.inner.subs.clone();
        let session = d.session.clone();
        let tdeps = TickerDeps {
            bus: d.bus.clone(),
            clock: d.clock.clone(),
            latest: handle.inner.latest.clone(),
            status: handle.inner.status.clone(),
            desired: Arc::new(move || desired_subs.lock().desired()),
            on_auth_rejected: Arc::new(move |generation| session.report_feed_rejected(generation)),
            db: Some(d.db.clone()),
            ws_url: WS_URL.to_string(),
        };
        tauri::async_runtime::spawn(ticker::run(tdeps, rx));
        ui_ticks::spawn(handle.inner.latest.clone(), d.bus.clone(), d.instruments.index_handle(), d.clock.clone());
        handle.spawn_listener();
        handle
    }

    /// Lossless listener: connect on `SessionActivated`, stop on `SessionEnded`,
    /// re-resolve tokens and subscribe the dashboard instrument on `InstrumentsLoaded`.
    fn spawn_listener(&self) {
        let mut inbox = self.inner.deps.bus.inbox("market", crate::events::filters::market);
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(env) = inbox.recv().await {
                match &env.event {
                    AppEvent::SessionActivated { generation, .. } => match this.inner.deps.session.auth() {
                        Ok(auth) if auth.generation >= *generation => {
                            this.inner.ticker.send(TickerCommand::Connect { auth });
                        }
                        Ok(_) => tracing::debug!("feed connect skipped: older session generation"),
                        Err(e) => tracing::debug!(error = %e, "feed connect skipped: no active session"),
                    },
                    AppEvent::SessionEnded { .. } => {
                        this.inner.ticker.send(TickerCommand::Disconnect);
                    }
                    AppEvent::InstrumentsLoaded { .. } => this.on_instruments_loaded().await,
                    _ => {}
                }
            }
        });
    }

    async fn on_instruments_loaded(&self) {
        let index = self.inner.deps.instruments.index();
        let changes = self.inner.subs.lock().rekey(&index);
        if !changes.is_empty() {
            tracing::info!(changes = changes.len(), "subscriptions re-resolved after a master contract load");
        }
        self.apply_changes(changes);
        if self.inner.subs.lock().has_owner(&SubscriptionOwner::DashboardView) {
            return;
        }
        match self.inner.deps.instruments.dashboard_instrument().await {
            Ok(row) => {
                let item = InstrumentRef { symbol: row.symbol, exchange: row.exchange };
                if let Err(e) = self.subscribe_now(vec![item], MdMode::Full, SubscriptionOwner::DashboardView) {
                    tracing::warn!(error = %e, "dashboard instrument subscribe failed");
                }
            }
            Err(e) => tracing::info!(error = %e, "no dashboard instrument to subscribe"),
        }
    }

    /// A triggering event (main window focus): the feed tries once more when it
    /// stopped because Kite refused the socket of a valid session.
    pub fn retry_feed(&self) {
        self.inner.ticker.send(TickerCommand::Retry);
    }

    /// The conflated store (consumers call `register`).
    pub fn latest(&self) -> Arc<LatestStore> {
        self.inner.latest.clone()
    }

    /// Current feed status.
    pub fn status(&self) -> MdStatus {
        self.inner.status.snapshot()
    }

    /// Sends subscription changes to the store and the socket.
    fn apply_changes(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let mut sub = Vec::new();
        let mut unsub = Vec::new();
        for c in changes {
            match c {
                Change::Subscribe(t, m) | Change::SetMode(t, m) => {
                    self.inner.latest.track(t);
                    sub.push((t, m));
                }
                Change::Unsubscribe(t) => {
                    self.inner.latest.remove(t);
                    unsub.push(t);
                }
            }
        }
        if !unsub.is_empty() {
            self.inner.ticker.send(TickerCommand::Unsubscribe { tokens: unsub });
        }
        if !sub.is_empty() {
            self.inner.ticker.send(TickerCommand::Subscribe { tokens: sub });
        }
        let n = self.inner.subs.lock().len() as u32;
        self.inner.status.set_subscription_count(n);
    }

    /// Synchronous subscribe used by commands, books and the paper engine.
    /// `Positions`, `PaperOrder`, `Watchlist` and `ChartView` owners skip
    /// instruments that cannot be resolved (one expired watchlist row must not
    /// fail the whole list); other owners fail on the first one.
    pub fn subscribe_now(
        &self,
        items: Vec<InstrumentRef>,
        mode: MdMode,
        owner: SubscriptionOwner,
    ) -> AppResult<Vec<SubscriptionView>> {
        let lenient = matches!(
            owner,
            SubscriptionOwner::Positions
                | SubscriptionOwner::PaperOrder(_)
                | SubscriptionOwner::Watchlist
                | SubscriptionOwner::ChartView(_)
        );
        let mut recs: Vec<InstrumentRecord> = Vec::with_capacity(items.len());
        for item in &items {
            match self.inner.deps.instruments.resolve(item) {
                Ok(r) if is_currency_token(r.token) => {
                    let e = AppError::validation(format!(
                        "{} is a currency instrument. Currency prices are not streamed in Phase 1.",
                        r.symbol
                    ));
                    if !lenient {
                        return Err(e);
                    }
                }
                Ok(r) => recs.push(r),
                Err(e) if lenient => tracing::debug!(error = %e, "subscribe skipped an instrument"),
                Err(e) => return Err(e),
            }
        }
        let (changes, views) = {
            let mut book = self.inner.subs.lock();
            let tokens: Vec<u32> = recs.iter().map(|r| r.token).collect();
            let new = book.count_new(&tokens);
            if book.len() + new > MAX_TOKENS {
                return Err(book.limit_error(new));
            }
            let mut changes = Vec::new();
            for r in &recs {
                if let Some(c) = book.add(r.token, r.instrument_ref(), owner.clone(), mode)? {
                    changes.push(c);
                }
            }
            let views: Vec<SubscriptionView> = recs.iter().filter_map(|r| book.view(r.token)).collect();
            (changes, views)
        };
        self.apply_changes(changes);
        Ok(views)
    }

    /// Synchronous unsubscribe (by the instruments as subscribed, so an
    /// instrument that left the master contract can still be released).
    pub fn unsubscribe_now(&self, items: Vec<InstrumentRef>, owner: SubscriptionOwner) -> Vec<SubscriptionView> {
        let (changes, views) = {
            let mut book = self.inner.subs.lock();
            let pairs = book.instruments();
            let mut changes = Vec::new();
            let mut tokens = Vec::new();
            for item in &items {
                let token = pairs
                    .iter()
                    .find(|(_, r)| r.symbol == item.symbol.trim() && r.exchange == item.exchange.trim())
                    .map(|(t, _)| *t);
                if let Some(t) = token {
                    tokens.push(t);
                    if let Some(c) = book.remove(t, &owner) {
                        changes.push(c);
                    }
                }
            }
            let views: Vec<SubscriptionView> = tokens.iter().filter_map(|t| book.view(*t)).collect();
            (changes, views)
        };
        self.apply_changes(changes);
        views
    }

    /// Removes `owner` from every token, synchronously.
    pub fn release_owner_now(&self, owner: &SubscriptionOwner) {
        let changes = self.inner.subs.lock().remove_owner(owner);
        self.apply_changes(changes);
    }

    /// Removes the owners of one window from every token: its `ChartView`
    /// panes, plus `Watchlist` when `label` is `main` (a chart window closed,
    /// or a webview reloaded and left owners behind).
    pub fn release_window_owners(&self, label: &str) {
        let changes = self.inner.subs.lock().remove_owners_where(|o| is_window_owner(o, label));
        if !changes.is_empty() {
            tracing::debug!(window = label, changes = changes.len(), "released the subscription owners of a window");
        }
        self.apply_changes(changes);
    }

    /// Adds `owner` for each instrument at `mode`. The UI may not pass a
    /// `paperOrder` owner. Errors when the set would exceed 3000 tokens.
    pub async fn subscribe(
        &self,
        items: Vec<InstrumentRef>,
        mode: MdMode,
        owner: SubscriptionOwner,
    ) -> AppResult<Vec<SubscriptionView>> {
        self.subscribe_now(items, mode, owner)
    }

    /// Removes `owner` from each instrument; tokens without owners are unsubscribed.
    pub async fn unsubscribe(&self, items: Vec<InstrumentRef>, owner: SubscriptionOwner) -> AppResult<Vec<SubscriptionView>> {
        Ok(self.unsubscribe_now(items, owner))
    }

    /// Removes `owner` from every token (paper order closed, positions emptied).
    pub async fn release_owner(&self, owner: SubscriptionOwner) -> AppResult<()> {
        self.release_owner_now(&owner);
        Ok(())
    }

    /// Current LatestStore values for initial render. Instruments without a
    /// received packet are left out (the UI shows `--`).
    pub fn latest_ticks(&self, items: &[InstrumentRef]) -> AppResult<Vec<TickView>> {
        let index = self.inner.deps.instruments.index();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        let now = self.inner.deps.clock.now_utc_ms();
        Ok(items
            .iter()
            .filter_map(|item| {
                let rec = index.get(item.exchange.trim(), item.symbol.trim())?;
                let slot = self.inner.latest.get(rec.token)?;
                (slot.received_at_ms > 0).then(|| slot.to_tick_view(rec, now))
            })
            .collect())
    }

    fn resolve_all(&self, items: &[InstrumentRef]) -> AppResult<Vec<InstrumentRecord>> {
        items.iter().map(|i| self.inner.deps.instruments.resolve(i)).collect()
    }

    /// Maps a Kite failure; a dead session is reported to the session actor.
    fn kite_error(&self, auth: &KiteAuth, e: KiteError) -> AppError {
        if e.is_session_dead() {
            self.inner.deps.session.report_token_rejected(auth.generation);
        }
        AppError::from(e)
    }

    /// One-shot `GET /quote` (up to 500 instruments).
    pub async fn quotes(&self, items: Vec<InstrumentRef>) -> AppResult<Vec<QuoteView>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        if items.len() > MAX_QUOTE_ITEMS {
            return Err(AppError::validation(format!("Ask for at most {MAX_QUOTE_ITEMS} instruments per quote request.")));
        }
        let recs = self.resolve_all(&items)?;
        let auth = self.inner.deps.session.auth()?;
        let keys: Vec<String> = recs.iter().map(|r| r.kite_key()).collect();
        let map = self.inner.deps.kite.quote(&auth, &keys).await.map_err(|e| self.kite_error(&auth, e))?;
        Ok(recs
            .iter()
            .filter_map(|r| map.get(&r.kite_key()).map(|q| q.to_quote_view(&r.symbol, &r.exchange)))
            .collect())
    }

    /// One-shot `GET /quote/ltp`.
    pub async fn ltp(&self, items: Vec<InstrumentRef>) -> AppResult<Vec<LtpView>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let recs = self.resolve_all(&items)?;
        let auth = self.inner.deps.session.auth()?;
        let keys: Vec<String> = recs.iter().map(|r| r.kite_key()).collect();
        let map = self.inner.deps.kite.ltp(&auth, &keys).await.map_err(|e| self.kite_error(&auth, e))?;
        Ok(recs
            .iter()
            .filter_map(|r| {
                map.get(&r.kite_key()).map(|l| LtpView {
                    symbol: r.symbol.clone(),
                    exchange: r.exchange.clone(),
                    ltp_paise: l.last_price,
                })
            })
            .collect())
    }

    /// One-shot historical candles (`from` and `to` are IST `YYYY-MM-DD HH:MM:SS`).
    pub async fn history(
        &self,
        instrument: InstrumentRef,
        interval: HistoryInterval,
        from: String,
        to: String,
    ) -> AppResult<Vec<Candle>> {
        let (Some(f), Some(t)) = (parse_ist_datetime(&from), parse_ist_datetime(&to)) else {
            return Err(AppError::validation("Use the time format YYYY-MM-DD HH:MM:SS (IST) for from and to."));
        };
        if f > t {
            return Err(AppError::validation("The start of the history range is after its end."));
        }
        let rec = self.inner.deps.instruments.resolve(&instrument)?;
        let auth = self.inner.deps.session.auth()?;
        let data = self
            .inner
            .deps
            .kite
            .historical(&auth, rec.token, interval, from.trim(), to.trim())
            .await
            .map_err(|e| self.kite_error(&auth, e))?;
        Ok(data.to_candles())
    }

    /// Chart history over `[from_ms, to_ms]` (UTC epoch ms), split into
    /// Kite-sized requests made one after another under the history limiter
    /// (charts spec 4.2). No partial result: the first failure is returned.
    pub async fn chart_bars(
        &self,
        instrument: InstrumentRef,
        interval: HistoryInterval,
        from_ms: i64,
        to_ms: i64,
    ) -> AppResult<ChartBars> {
        let d = &self.inner.deps;
        let to_ms = match history::clamp_range(from_ms, to_ms, d.clock.now_utc_ms()) {
            Ok(to) => to,
            Err(empty) => return Ok(empty),
        };
        let chunks = history::plan_chunks(interval, from_ms, to_ms)?;
        let rec = d.instruments.resolve(&instrument)?;
        let auth = d.session.auth()?;
        let token = rec.token;
        let result = history::fetch_chunks(&chunks, |from, to| {
            let kite = d.kite.clone();
            let auth = auth.clone();
            async move {
                kite.historical(&auth, token, interval, &format_ist_datetime(from), &format_ist_datetime(to))
                    .await
                    .map(|data| data.to_candles())
            }
        })
        .await;
        match result {
            Ok((candles, requests)) => {
                tracing::debug!(
                    symbol = %rec.symbol,
                    exchange = %rec.exchange,
                    interval = interval.kite_word(),
                    chunks = chunks.len(),
                    candles = candles.len(),
                    "chart history loaded"
                );
                Ok(ChartBars { candles, from_ms, to_ms, requests })
            }
            Err(e) => {
                if e.is_session_dead() {
                    d.session.report_token_rejected(auth.generation);
                }
                tracing::debug!(
                    symbol = %rec.symbol,
                    exchange = %rec.exchange,
                    interval = interval.kite_word(),
                    error_type = e.error_type(),
                    "chart history failed"
                );
                Err(history::map_history_error(e))
            }
        }
    }

    pub fn deps(&self) -> &MarketDeps {
        &self.inner.deps
    }
}
