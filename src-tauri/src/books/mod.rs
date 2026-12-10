//! Funds and books (owner: AGENT KITE). Spec section 7.
//!
//! `BooksActor` keeps one versioned snapshot per (mode, view) and emits
//! `books:snapshot`. LIVE data comes from `KiteBooks` (`live.rs`), PAPER data
//! from the paper engine; both return identical types in paise.
//!
//! LIVE refresh triggers, all one-shot (lossless inbox with
//! `events::filters::books`): `SessionActivated`; `FeedReconnected`;
//! `OrderFrameReceived` (fold the frame into the cached orderbook at once, then
//! a 300 ms debounce and `GET /orders`; on a filled quantity increase also
//! trades, positions and funds after a 500 ms debounce); `AppOrderOutcome`;
//! `ModeChanged`; `BooksRefreshRequested`. Debounces are armed by events only.
//! PAPER: `PaperCommitted` re-reads the changed views from the paper engine.
//! `InstrumentsLoaded` re-maps LIVE rows that were unmapped (no network).
//!
//! A failed read keeps the last good data with `status: unavailable` and its
//! age; never an empty list and never zero. Before the first good read of a
//! view a failure is reported as `unavailable` with empty data and the error.
//!
//! Each fetch takes a ticket; a result is committed only when no later fetch
//! of the same (mode, view) was committed first, so snapshots never go back
//! in time.

pub mod live;
pub mod mtm;

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use tokio::sync::mpsc;

use crate::clock::SharedClock;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::events::{AppEvent, EventBus};
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::{KiteClient, OrderFrame};
use crate::market::MarketDataHandle;
use crate::paper::PaperHandle;
use crate::types::{
    BookData, BookSnapshot, BookSource, BookStatus, BookView, FundsView, HoldingRow, InstrumentRef, MdMode, Mode,
    MtmUpdate, OrderRow, PositionRow, Started, SubscriptionOwner, TradeRow,
};

use live::KiteBooks;

/// Debounce for `GET /orders` after an order frame.
pub const ORDERS_DEBOUNCE: Duration = Duration::from_millis(300);
/// Debounce for trades, positions and funds after a fill.
pub const FILL_DEBOUNCE: Duration = Duration::from_millis(500);

/// A source of book data for one mode.
pub trait BooksSource: Send + Sync {
    fn funds(&self) -> impl Future<Output = AppResult<FundsView>> + Send;
    fn orders(&self) -> impl Future<Output = AppResult<Vec<OrderRow>>> + Send;
    fn trades(&self) -> impl Future<Output = AppResult<Vec<TradeRow>>> + Send;
    fn positions(&self) -> impl Future<Output = AppResult<Vec<PositionRow>>> + Send;
    fn holdings(&self) -> impl Future<Output = AppResult<Vec<HoldingRow>>> + Send;
}

/// Fetches one view from a source.
pub async fn fetch_view<S: BooksSource>(source: &S, view: BookView) -> AppResult<BookData> {
    Ok(match view {
        BookView::Funds => BookData::Funds(source.funds().await?),
        BookView::Orders => BookData::Orders(source.orders().await?),
        BookView::Trades => BookData::Trades(source.trades().await?),
        BookView::Positions => BookData::Positions(source.positions().await?),
        BookView::Holdings => BookData::Holdings(source.holdings().await?),
    })
}

/// Everything the books actor needs.
#[derive(Clone)]
pub struct BooksDeps {
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
    pub market: MarketDataHandle,
    pub paper: PaperHandle,
}

type Key = (Mode, BookView);

/// One cached snapshot plus the bookkeeping for unavailable semantics.
#[derive(Debug, Clone)]
struct Entry {
    snapshot: BookSnapshot,
    /// When the data was last read successfully (None: never).
    last_ok_ms: Option<i64>,
    /// Ticket of the fetch that produced the data.
    ticket: u64,
}

/// Pure snapshot store: versions, tickets, unavailable semantics.
#[derive(Debug, Default)]
pub struct SnapshotStore {
    entries: HashMap<Key, Entry>,
    versions: HashMap<Key, u64>,
    /// Per mode: the last ticket issued when the mode was cleared.
    floors: HashMap<Mode, u64>,
}

impl SnapshotStore {
    pub fn get(&self, mode: Mode, view: BookView) -> Option<&BookSnapshot> {
        self.entries.get(&(mode, view)).map(|e| &e.snapshot)
    }

    fn next_version(&mut self, key: Key) -> u64 {
        let v = self.versions.entry(key).or_insert(0);
        *v += 1;
        *v
    }

    /// Commits a fetch result. Returns the new snapshot, or `None` when a
    /// later fetch was already committed (this result is stale).
    pub fn commit(
        &mut self,
        mode: Mode,
        view: BookView,
        ticket: u64,
        result: Result<BookData, String>,
        now_ms: i64,
    ) -> Option<BookSnapshot> {
        let key = (mode, view);
        if self.floors.get(&mode).is_some_and(|f| ticket <= *f) {
            return None;
        }
        if let Some(e) = self.entries.get(&key) {
            if e.ticket > ticket {
                return None;
            }
        }
        let version = self.next_version(key);
        let prev = self.entries.get(&key).cloned();
        let entry = match result {
            Ok(data) => Entry {
                snapshot: BookSnapshot {
                    mode,
                    view,
                    version,
                    as_of_ms: now_ms,
                    source: BookSource::for_mode(mode),
                    status: BookStatus::Ok,
                    error: None,
                    age_ms: None,
                    data,
                },
                last_ok_ms: Some(now_ms),
                ticket,
            },
            Err(error) => {
                let (data, last_ok) = match prev {
                    Some(p) if p.last_ok_ms.is_some() => (p.snapshot.data, p.last_ok_ms),
                    _ => (BookData::empty(view), None),
                };
                Entry {
                    snapshot: BookSnapshot {
                        mode,
                        view,
                        version,
                        as_of_ms: last_ok.unwrap_or(now_ms),
                        source: BookSource::for_mode(mode),
                        status: BookStatus::Unavailable,
                        error: Some(error),
                        age_ms: last_ok.map(|t| now_ms - t),
                        data,
                    },
                    last_ok_ms: last_ok,
                    ticket,
                }
            }
        };
        let snap = entry.snapshot.clone();
        self.entries.insert(key, entry);
        Some(snap)
    }

    /// Replaces the data of an existing snapshot (frame fold, re-map) with a
    /// new version. Returns the new snapshot, or `None` when there is none.
    pub fn amend(&mut self, mode: Mode, view: BookView, f: impl FnOnce(&mut BookData) -> bool) -> Option<BookSnapshot> {
        let key = (mode, view);
        let mut data = self.entries.get(&key)?.snapshot.data.clone();
        if !f(&mut data) {
            return None;
        }
        let version = self.next_version(key);
        let e = self.entries.get_mut(&key)?;
        e.snapshot.data = data;
        e.snapshot.version = version;
        Some(e.snapshot.clone())
    }

    /// Drops every snapshot of a mode (versions keep counting up). Results of
    /// fetches that started before the clear (`ticket` at or below `floor`)
    /// are refused afterwards.
    pub fn clear_mode(&mut self, mode: Mode, floor: u64) {
        self.entries.retain(|(m, _), _| *m != mode);
        self.floors.insert(mode, floor);
    }

    /// Cached positions of a mode.
    pub fn positions(&self, mode: Mode) -> Vec<PositionRow> {
        match self.get(mode, BookView::Positions).map(|s| &s.data) {
            Some(BookData::Positions(rows)) => rows.clone(),
            _ => Vec::new(),
        }
    }
}

/// Folds an order frame into an orderbook. Returns true when the frame's
/// filled quantity grew compared with the cached row (or a new row has fills).
pub fn fold_frame(rows: &mut Vec<OrderRow>, row: OrderRow) -> bool {
    match rows.iter_mut().find(|r| r.order_id == row.order_id) {
        Some(existing) => {
            let grew = row.filled_quantity > existing.filled_quantity;
            // A working frame never reopens a terminal row.
            let terminal = matches!(existing.status.as_str(), "COMPLETE" | "CANCELLED" | "REJECTED");
            if terminal && row.working {
                return false;
            }
            let filled = row.filled_quantity.max(existing.filled_quantity);
            *existing = OrderRow { filled_quantity: filled, ..row };
            grew
        }
        None => {
            let grew = row.filled_quantity > 0;
            rows.push(row);
            grew
        }
    }
}

/// Internal actor messages.
enum ActorMsg {
    Refresh { mode: Mode, views: Vec<BookView> },
    FetchDone { mode: Mode, view: BookView, ticket: u64, generation: u64, result: AppResult<BookData> },
    OrdersDebounce,
    FillDebounce,
}

struct Inner {
    deps: BooksDeps,
    store: RwLock<SnapshotStore>,
    tickets: AtomicU64,
    tx: mpsc::UnboundedSender<ActorMsg>,
    /// Instruments currently subscribed with owner `Positions`.
    pos_subs: Mutex<HashSet<InstrumentRef>>,
}

/// Cloneable handle to the books actor.
#[derive(Clone)]
pub struct BooksHandle {
    inner: Arc<Inner>,
}

impl BooksHandle {
    /// Creates the handle and starts the actor (event inbox) and the MTM task.
    pub fn spawn(deps: BooksDeps) -> BooksHandle {
        let (tx, rx) = mpsc::unbounded_channel();
        let inbox = deps.bus.inbox("books", crate::events::filters::books);
        let handle = BooksHandle {
            inner: Arc::new(Inner {
                deps,
                store: RwLock::new(SnapshotStore::default()),
                tickets: AtomicU64::new(0),
                tx,
                pos_subs: Mutex::new(HashSet::new()),
            }),
        };
        let actor = Actor { h: handle.clone(), in_flight: HashSet::new(), again: HashSet::new(), orders_armed: false, fills_armed: false };
        tauri::async_runtime::spawn(actor.run(inbox, rx));
        let mtm = handle.clone();
        tauri::async_runtime::spawn(async move { mtm.run_mtm().await });
        handle
    }

    fn now(&self) -> i64 {
        self.inner.deps.clock.now_utc_ms()
    }

    fn next_ticket(&self) -> u64 {
        self.inner.tickets.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn live_source(&self) -> KiteBooks {
        let d = &self.inner.deps;
        KiteBooks { kite: d.kite.clone(), session: d.session.clone(), index: d.instruments.index_handle() }
    }

    /// One read from the source of `mode`.
    async fn fetch_once(&self, mode: Mode, view: BookView) -> AppResult<BookData> {
        match mode {
            Mode::Live => fetch_view(&self.live_source(), view).await,
            Mode::Paper => self.inner.deps.paper.book(view).await,
        }
    }

    /// Commits a result and publishes the snapshot. Returns the stored snapshot.
    fn commit(&self, mode: Mode, view: BookView, ticket: u64, result: &AppResult<BookData>) -> Option<BookSnapshot> {
        let now = self.now();
        let r = match result {
            Ok(d) => Ok(d.clone()),
            Err(e) => Err(match &e.detail {
                Some(d) => format!("{} {d}", e.message),
                None => e.message.clone(),
            }),
        };
        let snap = self.inner.store.write().commit(mode, view, ticket, r, now)?;
        self.publish(&snap);
        if view == BookView::Positions {
            self.sync_position_subscriptions();
        }
        Some(snap)
    }

    fn publish(&self, snap: &BookSnapshot) {
        self.inner.deps.bus.publish(Some(snap.mode), AppEvent::BookSnapshot(Box::new(snap.clone())));
    }

    /// Latest snapshot for (mode, view). When none exists yet, fetches once.
    pub async fn get(&self, mode: Mode, view: BookView) -> AppResult<BookSnapshot> {
        if let Some(s) = self.cached(mode, view) {
            return Ok(s);
        }
        if mode == Mode::Live && !self.inner.deps.session.is_active() {
            return Err(AppError::not_logged_in());
        }
        let ticket = self.next_ticket();
        let generation = self.inner.deps.session.generation();
        let result = self.fetch_once(mode, view).await;
        if let Err(e) = &result {
            if e.kind == ErrorKind::NotLoggedIn {
                return Err(e.clone());
            }
        }
        // The session changed while the read was in flight (logout, token
        // rejection, another login): never store or show the old session's book.
        if mode == Mode::Live && generation != self.inner.deps.session.generation() {
            return match self.cached(mode, view) {
                Some(s) => Ok(s),
                None => Err(AppError::not_logged_in()),
            };
        }
        match self.commit(mode, view, ticket, &result) {
            Some(s) => Ok(s),
            None => self.cached(mode, view).ok_or_else(|| AppError::internal("The book could not be read.")),
        }
    }

    /// Starts a one-shot refresh of `views` (all when `None`). Results arrive as
    /// `books:snapshot`.
    pub async fn refresh(&self, mode: Mode, views: Option<Vec<BookView>>) -> AppResult<Started> {
        if mode == Mode::Live && !self.inner.deps.session.is_active() {
            return Err(AppError::not_logged_in());
        }
        let views = views.filter(|v| !v.is_empty()).unwrap_or_else(|| BookView::ALL.to_vec());
        self.inner
            .tx
            .send(ActorMsg::Refresh { mode, views })
            .map_err(|_| AppError::internal("The books service stopped. Restart the app."))?;
        Ok(Started::YES)
    }

    /// Cached snapshot without fetching.
    pub fn cached(&self, mode: Mode, view: BookView) -> Option<BookSnapshot> {
        self.inner.store.read().get(mode, view).cloned()
    }

    pub fn deps(&self) -> &BooksDeps {
        &self.inner.deps
    }

    /// Keeps the `Positions` subscriptions equal to the open positions of
    /// both modes (mapped rows only).
    fn sync_position_subscriptions(&self) {
        let desired: HashSet<InstrumentRef> = {
            let store = self.inner.store.read();
            [Mode::Live, Mode::Paper]
                .iter()
                .flat_map(|m| store.positions(*m))
                .filter(|p| p.net_qty != 0 && p.symbol_mapped)
                .map(|p| InstrumentRef { symbol: p.symbol, exchange: p.exchange })
                .collect()
        };
        let (add, remove) = {
            let mut subs = self.inner.pos_subs.lock();
            let add: Vec<InstrumentRef> = desired.difference(&subs).cloned().collect();
            let remove: Vec<InstrumentRef> = subs.difference(&desired).cloned().collect();
            *subs = desired;
            (add, remove)
        };
        if add.is_empty() && remove.is_empty() {
            return;
        }
        let market = self.inner.deps.market.clone();
        tauri::async_runtime::spawn(async move {
            if !add.is_empty() {
                if let Err(e) = market.subscribe(add, MdMode::Quote, SubscriptionOwner::Positions).await {
                    tracing::debug!(error = %e, "positions subscribe failed");
                }
            }
            if !remove.is_empty() {
                if let Err(e) = market.unsubscribe(remove, SubscriptionOwner::Positions).await {
                    tracing::debug!(error = %e, "positions unsubscribe failed");
                }
            }
        });
    }

    /// MTM consumer: wakes on ticks, waits the event-armed throttle once,
    /// drains, recomputes open positions and publishes `books:mtm` per mode.
    async fn run_mtm(&self) {
        let consumer = self.inner.deps.market.latest().register("books-mtm", false);
        loop {
            consumer.changed().await;
            // Throttle armed by this tick: everything changing meanwhile is
            // drained together.
            tokio::time::sleep(mtm::MTM_THROTTLE).await;
            let drained = consumer.drain();
            if drained.is_empty() {
                continue;
            }
            let ltps: HashMap<u32, i64> =
                drained.iter().filter(|d| d.slot.ltp_paise > 0).map(|d| (d.slot.token, d.slot.ltp_paise)).collect();
            for mode in [Mode::Live, Mode::Paper] {
                let positions = self.inner.store.read().positions(mode);
                if positions.is_empty() {
                    continue;
                }
                let rows = mtm::mtm_rows(&positions, &ltps);
                if !rows.is_empty() {
                    self.inner.deps.bus.publish(Some(mode), AppEvent::BooksMtm(MtmUpdate { mode, rows }));
                }
            }
        }
    }
}

/// Event-driven refresh logic. Owns the in-flight bookkeeping.
struct Actor {
    h: BooksHandle,
    in_flight: HashSet<Key>,
    again: HashSet<Key>,
    orders_armed: bool,
    fills_armed: bool,
}

impl Actor {
    async fn run(mut self, mut inbox: crate::events::Inbox, mut rx: mpsc::UnboundedReceiver<ActorMsg>) {
        loop {
            tokio::select! {
                biased;
                msg = rx.recv() => match msg {
                    Some(m) => self.on_msg(m),
                    None => break,
                },
                env = inbox.recv() => match env {
                    Some(env) => self.on_event(&env.event),
                    None => break,
                },
            }
        }
        tracing::info!("books actor stopped");
    }

    fn session_active(&self) -> bool {
        self.h.inner.deps.session.is_active()
    }

    fn refresh(&mut self, mode: Mode, views: &[BookView]) {
        if mode == Mode::Live && !self.session_active() {
            return;
        }
        for &view in views {
            let key = (mode, view);
            if self.in_flight.contains(&key) {
                self.again.insert(key);
            } else {
                self.start_fetch(key);
            }
        }
    }

    fn start_fetch(&mut self, key: Key) {
        self.in_flight.insert(key);
        let (mode, view) = key;
        let h = self.h.clone();
        let ticket = h.next_ticket();
        let generation = h.inner.deps.session.generation();
        tauri::async_runtime::spawn(async move {
            let result = h.fetch_once(mode, view).await;
            let _ = h.inner.tx.send(ActorMsg::FetchDone { mode, view, ticket, generation, result });
        });
    }

    fn arm(&mut self, fills: bool) {
        let armed = if fills { &mut self.fills_armed } else { &mut self.orders_armed };
        if *armed {
            return;
        }
        *armed = true;
        let tx = self.h.inner.tx.clone();
        let (delay, msg) =
            if fills { (FILL_DEBOUNCE, ActorMsg::FillDebounce) } else { (ORDERS_DEBOUNCE, ActorMsg::OrdersDebounce) };
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = tx.send(msg);
        });
    }

    fn on_msg(&mut self, msg: ActorMsg) {
        match msg {
            ActorMsg::Refresh { mode, views } => self.refresh(mode, &views),
            ActorMsg::FetchDone { mode, view, ticket, generation, result } => {
                let key = (mode, view);
                self.in_flight.remove(&key);
                let stale_session = mode == Mode::Live && generation != self.h.inner.deps.session.generation();
                let not_logged_in = matches!(&result, Err(e) if e.kind == ErrorKind::NotLoggedIn);
                if !stale_session && !not_logged_in {
                    self.h.commit(mode, view, ticket, &result);
                }
                if self.again.remove(&key) {
                    self.refresh(mode, &[view]);
                }
            }
            ActorMsg::OrdersDebounce => {
                self.orders_armed = false;
                self.refresh(Mode::Live, &[BookView::Orders]);
            }
            ActorMsg::FillDebounce => {
                self.fills_armed = false;
                self.refresh(Mode::Live, &[BookView::Trades, BookView::Positions, BookView::Funds]);
            }
        }
    }

    fn on_event(&mut self, event: &AppEvent) {
        match event {
            AppEvent::SessionActivated { .. } => self.refresh(Mode::Live, &BookView::ALL),
            AppEvent::SessionEnded { .. } => {
                let floor = self.h.inner.tickets.load(Ordering::SeqCst);
                self.h.inner.store.write().clear_mode(Mode::Live, floor);
                self.again.retain(|(m, _)| *m != Mode::Live);
                self.h.sync_position_subscriptions();
            }
            AppEvent::FeedReconnected { .. } => self.refresh(Mode::Live, &BookView::ALL),
            AppEvent::InstrumentsLoaded { .. } => self.remap_live(),
            AppEvent::OrderFrameReceived(frame) => self.on_frame(frame),
            // A frame that could not be read still means something changed at
            // Kite: read the orderbook and the fill-dependent views again.
            AppEvent::OrderFrameUnreadable { .. } => {
                self.arm(false);
                self.arm(true);
            }
            AppEvent::ModeChanged { to, .. } => self.refresh(*to, &BookView::ALL),
            AppEvent::BooksRefreshRequested { mode, views } => {
                let views = if views.is_empty() { BookView::ALL.to_vec() } else { views.clone() };
                self.refresh(*mode, &views)
            }
            AppEvent::AppOrderOutcome(o) if o.mode == Mode::Live => self.arm(false),
            AppEvent::PaperCommitted { views } => {
                let views = if views.is_empty() { BookView::ALL.to_vec() } else { views.clone() };
                self.refresh(Mode::Paper, &views)
            }
            _ => {}
        }
    }

    /// Folds a LIVE order frame into the cached orderbook, then arms the
    /// debounced reads.
    fn on_frame(&mut self, frame: &OrderFrame) {
        let index = self.h.inner.deps.instruments.index();
        let row = live::map_frame(frame, &index);
        let mut grew = row.filled_quantity > 0;
        let snap = self.h.inner.store.write().amend(Mode::Live, BookView::Orders, |data| match data {
            BookData::Orders(rows) => {
                grew = fold_frame(rows, row);
                true
            }
            _ => false,
        });
        if let Some(s) = snap {
            self.h.publish(&s);
        }
        self.arm(false);
        if grew {
            self.arm(true);
        }
    }

    /// Re-maps LIVE rows that were unmapped when fetched.
    fn remap_live(&mut self) {
        let index = self.h.inner.deps.instruments.index();
        let mut published = Vec::new();
        {
            let mut store = self.h.inner.store.write();
            for view in [BookView::Orders, BookView::Trades, BookView::Positions, BookView::Holdings] {
                let snap = store.amend(Mode::Live, view, |data| match data {
                    BookData::Orders(r) => live::remap_orders(r, &index),
                    BookData::Trades(r) => live::remap_trades(r, &index),
                    BookData::Positions(r) => live::remap_positions(r, &index),
                    BookData::Holdings(r) => live::remap_holdings(r, &index),
                    BookData::Funds(_) => false,
                });
                if let Some(s) = snap {
                    published.push(s);
                }
            }
        }
        let positions_changed = published.iter().any(|s| s.view == BookView::Positions);
        for s in &published {
            self.h.publish(s);
        }
        if positions_changed {
            self.h.sync_position_subscriptions();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Action;

    fn order(id: &str, status: &str, filled: i64) -> OrderRow {
        OrderRow {
            order_id: id.into(),
            exchange_order_id: None,
            tag: None,
            app_order: false,
            symbol: "S".into(),
            exchange: "NSE".into(),
            brsymbol: "S".into(),
            brexchange: "NSE".into(),
            symbol_mapped: true,
            token: None,
            action: Action::Buy,
            quantity: 10,
            filled_quantity: filled,
            pending_quantity: 10 - filled,
            cancelled_quantity: 0,
            price_type: "LIMIT".into(),
            product: "CNC".into(),
            validity: None,
            variety: None,
            price_paise: Some(100),
            trigger_price_paise: None,
            average_price_paise: None,
            status: status.into(),
            status_message: None,
            order_time_ms: None,
            exchange_time_ms: None,
            modify_count: None,
            working: crate::orders::is_working_status(status),
        }
    }

    #[test]
    fn unavailable_keeps_last_good_data_and_age() {
        let mut s = SnapshotStore::default();
        // First read fails: unavailable, empty data, no age.
        let a = s.commit(Mode::Live, BookView::Orders, 1, Err("down".into()), 1_000).unwrap();
        assert_eq!(a.status, BookStatus::Unavailable);
        assert_eq!(a.age_ms, None);
        assert_eq!(a.version, 1);
        // Good read.
        let b = s.commit(Mode::Live, BookView::Orders, 2, Ok(BookData::Orders(vec![order("1", "OPEN", 0)])), 2_000).unwrap();
        assert_eq!(b.status, BookStatus::Ok);
        assert_eq!(b.version, 2);
        // Failed read keeps the rows, reports the age.
        let c = s.commit(Mode::Live, BookView::Orders, 3, Err("timeout".into()), 7_000).unwrap();
        assert_eq!(c.status, BookStatus::Unavailable);
        assert_eq!(c.age_ms, Some(5_000));
        assert_eq!(c.as_of_ms, 2_000);
        assert!(matches!(&c.data, BookData::Orders(r) if r.len() == 1));
        assert_eq!(c.error.as_deref(), Some("timeout"));
        // An older ticket arriving late is ignored.
        assert!(s.commit(Mode::Live, BookView::Orders, 2, Ok(BookData::Orders(vec![])), 8_000).is_none());
        // Versions keep counting after a clear.
        s.clear_mode(Mode::Live, 3);
        assert!(s.get(Mode::Live, BookView::Orders).is_none());
        // A fetch that started before the clear (ticket 3) cannot bring the old
        // session's data back.
        assert!(s.commit(Mode::Live, BookView::Positions, 3, Ok(BookData::Positions(vec![])), 8_500).is_none());
        let d = s.commit(Mode::Live, BookView::Orders, 4, Ok(BookData::Orders(vec![])), 9_000).unwrap();
        assert_eq!(d.version, 4);
    }

    #[test]
    fn frame_fold_rules() {
        let mut rows = vec![order("1", "OPEN", 0)];
        // Partial fill grows.
        assert!(fold_frame(&mut rows, order("1", "OPEN", 4)));
        assert_eq!(rows[0].filled_quantity, 4);
        // Same fill again: no growth.
        assert!(!fold_frame(&mut rows, order("1", "OPEN", 4)));
        // Complete.
        assert!(fold_frame(&mut rows, order("1", "COMPLETE", 10)));
        // A late working frame does not reopen a terminal row.
        assert!(!fold_frame(&mut rows, order("1", "OPEN", 4)));
        assert_eq!(rows[0].status, "COMPLETE");
        // A new order is appended.
        assert!(!fold_frame(&mut rows, order("2", "OPEN", 0)));
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn amend_bumps_version() {
        let mut s = SnapshotStore::default();
        assert!(s.amend(Mode::Live, BookView::Orders, |_| true).is_none());
        s.commit(Mode::Live, BookView::Orders, 1, Ok(BookData::Orders(vec![])), 1).unwrap();
        let a = s
            .amend(Mode::Live, BookView::Orders, |d| match d {
                BookData::Orders(r) => {
                    r.push(order("9", "OPEN", 0));
                    true
                }
                _ => false,
            })
            .unwrap();
        assert_eq!(a.version, 2);
        assert!(s.amend(Mode::Live, BookView::Orders, |_| false).is_none());
    }
}
