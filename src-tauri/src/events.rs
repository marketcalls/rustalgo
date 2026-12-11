//! Event bus (spec section 3).
//!
//! Two delivery paths share one sequence counter:
//!
//! - a `tokio::sync::broadcast` of `Arc<Envelope>` for best-effort consumers
//!   (the UI emitter). A lagging receiver logs and asks the UI to resync
//!   (`ui:resync`); it never blocks publishers.
//! - lossless `mpsc::unbounded` inboxes for actors that must not miss events
//!   (BooksActor, PaperExchange, journal mirror, market data supervisor).
//!   Each inbox has a filter so it only receives the kinds it handles.
//!
//! Every envelope carries `seq` (monotonic per process), `at_ms` (UTC epoch ms),
//! `mode` (`live`, `paper` or none) and the event. Events never carry secrets.
//!
//! Publishing is synchronous and cheap (no await): call [`EventBus::publish`]
//! after a state change is committed.

use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::sync::{broadcast, mpsc};

use crate::clock::SharedClock;
use crate::kite::OrderFrame;
use crate::types::{
    AlertView, BookSnapshot, BookView, InstrumentsStatus, JournalEntry, MdStatus, Mode, ModeView, MtmUpdate,
    OrderRequest, OrderUpdateView, PlaceOutcome, SessionView, Severity, TickView,
};

/// Capacity of the best-effort broadcast channel.
pub const BROADCAST_CAPACITY: usize = 4096;

/// UI event names (spec section 12). The frontend listens to exactly these.
pub mod names {
    pub const SESSION_CHANGED: &str = "session:changed";
    pub const INSTRUMENTS_STATUS: &str = "instruments:status";
    pub const MD_STATUS: &str = "md:status";
    pub const MD_TICKS: &str = "md:ticks";
    pub const MODE_CHANGED: &str = "mode:changed";
    pub const BOOKS_SNAPSHOT: &str = "books:snapshot";
    pub const BOOKS_MTM: &str = "books:mtm";
    pub const ORDER_UPDATE: &str = "order:update";
    pub const ALERT: &str = "alert";
    pub const JOURNAL_APPENDED: &str = "journal:appended";
    pub const UI_RESYNC: &str = "ui:resync";

    pub const ALL: [&str; 11] = [
        SESSION_CHANGED,
        INSTRUMENTS_STATUS,
        MD_STATUS,
        MD_TICKS,
        MODE_CHANGED,
        BOOKS_SNAPSHOT,
        BOOKS_MTM,
        ORDER_UPDATE,
        ALERT,
        JOURNAL_APPENDED,
        UI_RESYNC,
    ];
}

/// How a session became active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivationOrigin {
    /// Interactive login (master contract is always downloaded).
    Login,
    /// Token from the credential store verified at startup or on a later trigger.
    Reuse,
}

/// Why a session stopped being usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionEndReason {
    Logout,
    /// The 06:00 IST expiry timer fired.
    Expired,
    /// Kite answered 403 or `TokenException` and `/user/profile` confirmed it.
    TokenRejected,
    /// API key or secret changed while active.
    CredentialsChanged,
}

/// Which order operation an outcome belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OrderOp {
    Place,
    Modify,
    Cancel,
}

/// Result of an app-initiated order operation (journal, books refresh, unknown follow-up).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppOrderOutcome {
    pub mode: Mode,
    pub op: OrderOp,
    pub tag: String,
    pub order_id: Option<String>,
    pub symbol: String,
    pub exchange: String,
    pub outcome: PlaceOutcome,
    pub message: Option<String>,
    pub error_type: Option<String>,
}

/// Every event in the app. Variants that the UI sees map to one event name in
/// [`AppEvent::ui_event`]; the rest are internal triggers for actors.
#[derive(Debug, Clone)]
pub enum AppEvent {
    // Session ----------------------------------------------------------------
    /// UI: `session:changed`. Published on every state change.
    SessionChanged(SessionView),
    /// Internal. Arms the expiry timer, connects the feed, checks the master
    /// contract, triggers the LIVE books fetch and the paper rollover check.
    SessionActivated { generation: u64, origin: ActivationOrigin },
    /// Internal. Stops the feed and drops cached LIVE data.
    SessionEnded { generation: u64, reason: SessionEndReason },

    // Instruments --------------------------------------------------------------
    /// UI: `instruments:status`. Progress updates are conflated by the publisher
    /// (at most 4 per second, armed by progress).
    InstrumentsStatusChanged(InstrumentsStatus),
    /// Internal. The in-memory index was rebuilt from a new load.
    InstrumentsLoaded { generation: u64, rows: u64 },

    // Market data ---------------------------------------------------------------
    /// UI: `md:status`.
    MdStatusChanged(MdStatus),
    /// Internal. A new WebSocket connection delivered its first frame after a
    /// reconnect; LIVE books refresh once.
    FeedReconnected { connection: u64 },
    /// UI: `md:ticks`. One event-armed 150 ms batch of changed slots.
    Ticks(Vec<TickView>),
    /// Internal, lossless. A WebSocket `order` text frame (LIVE).
    OrderFrameReceived(OrderFrame),
    /// Internal, lossless. An `order` text frame that could not be read.
    /// Journaled; BooksActor still arms the debounced LIVE reads.
    OrderFrameUnreadable { reason: String },

    // Mode -----------------------------------------------------------------------
    /// UI: `mode:changed` with `{ mode: to }`. Journaled.
    ModeChanged { from: Mode, to: Mode },

    // Books ----------------------------------------------------------------------
    /// UI: `books:snapshot`.
    BookSnapshot(Box<BookSnapshot>),
    /// UI: `books:mtm`.
    BooksMtm(MtmUpdate),
    /// Internal. The user pressed Refresh or a command asked for a refresh.
    BooksRefreshRequested { mode: Mode, views: Vec<BookView> },

    // Orders ---------------------------------------------------------------------
    /// UI: `order:update`. Each order frame or paper order change.
    OrderUpdate(OrderUpdateView),
    /// Internal. An `app_orders` intent row was written (journal).
    AppOrderIntent { mode: Mode, tag: String, request: OrderRequest },
    /// Internal. Outcome of a place, modify or cancel (journal, books refresh,
    /// the one-shot `GET /orders` follow-up on `unknown`).
    AppOrderOutcome(AppOrderOutcome),

    // Paper ----------------------------------------------------------------------
    /// Internal. A paper transaction committed and these views changed;
    /// BooksActor emits fresh PAPER snapshots.
    PaperCommitted { views: Vec<BookView> },
    /// Internal. Day rollover ran (the paper engine journals it in its own transaction).
    PaperDayRolledOver { from_day: String, to_day: String },
    /// Internal. MIS square-off ran for an exchange (journaled by the paper engine).
    PaperSquareOff { exchange: String, closed: u32, cancelled: u32 },
    /// Internal. The paper account was reset (journaled by the paper engine).
    PaperAccountReset { epoch: i64, capital_paise: i64 },

    // UI -------------------------------------------------------------------------
    /// UI: `alert`. Also journaled.
    Alert(AlertView),
    /// UI: `journal:appended`. Published by the journal after a row is committed.
    JournalAppended(JournalEntry),
}

impl AppEvent {
    /// Stable kind name (journal `kind`, logs).
    pub fn kind(&self) -> &'static str {
        match self {
            AppEvent::SessionChanged(_) => "SessionChanged",
            AppEvent::SessionActivated { .. } => "SessionActivated",
            AppEvent::SessionEnded { .. } => "SessionEnded",
            AppEvent::InstrumentsStatusChanged(_) => "InstrumentsStatusChanged",
            AppEvent::InstrumentsLoaded { .. } => "InstrumentsLoaded",
            AppEvent::MdStatusChanged(_) => "MdStatusChanged",
            AppEvent::FeedReconnected { .. } => "FeedReconnected",
            AppEvent::Ticks(_) => "Ticks",
            AppEvent::OrderFrameReceived(_) => "OrderFrameReceived",
            AppEvent::OrderFrameUnreadable { .. } => "OrderFrameUnreadable",
            AppEvent::ModeChanged { .. } => "ModeChanged",
            AppEvent::BookSnapshot(_) => "BookSnapshot",
            AppEvent::BooksMtm(_) => "BooksMtm",
            AppEvent::BooksRefreshRequested { .. } => "BooksRefreshRequested",
            AppEvent::OrderUpdate(_) => "OrderUpdate",
            AppEvent::AppOrderIntent { .. } => "AppOrderIntent",
            AppEvent::AppOrderOutcome(_) => "AppOrderOutcome",
            AppEvent::PaperCommitted { .. } => "PaperCommitted",
            AppEvent::PaperDayRolledOver { .. } => "PaperDayRolledOver",
            AppEvent::PaperSquareOff { .. } => "PaperSquareOff",
            AppEvent::PaperAccountReset { .. } => "PaperAccountReset",
            AppEvent::Alert(_) => "Alert",
            AppEvent::JournalAppended(_) => "JournalAppended",
        }
    }

    /// The UI event name and payload for this event, or `None` for internal events.
    pub fn ui_event(&self) -> Option<(&'static str, serde_json::Value)> {
        fn v<T: Serialize>(t: &T) -> serde_json::Value {
            serde_json::to_value(t).unwrap_or(serde_json::Value::Null)
        }
        Some(match self {
            AppEvent::SessionChanged(s) => (names::SESSION_CHANGED, v(s)),
            AppEvent::InstrumentsStatusChanged(s) => (names::INSTRUMENTS_STATUS, v(s)),
            AppEvent::MdStatusChanged(s) => (names::MD_STATUS, v(s)),
            AppEvent::Ticks(t) => (names::MD_TICKS, v(t)),
            AppEvent::ModeChanged { to, .. } => (names::MODE_CHANGED, v(&ModeView { mode: *to })),
            AppEvent::BookSnapshot(s) => (names::BOOKS_SNAPSHOT, v(s.as_ref())),
            AppEvent::BooksMtm(m) => (names::BOOKS_MTM, v(m)),
            AppEvent::OrderUpdate(o) => (names::ORDER_UPDATE, v(o)),
            AppEvent::Alert(a) => (names::ALERT, v(a)),
            AppEvent::JournalAppended(j) => (names::JOURNAL_APPENDED, v(j)),
            _ => return None,
        })
    }
}

/// One published event.
#[derive(Debug, Clone)]
pub struct Envelope {
    pub seq: u64,
    pub at_ms: i64,
    pub mode: Option<Mode>,
    pub event: AppEvent,
}

impl Envelope {
    pub fn kind(&self) -> &'static str {
        self.event.kind()
    }
}

/// Wire shape of every UI event except `ui:resync`:
/// `{ seq, atMs, mode?, payload }`. The UI drops frames with `seq <= lastSeq`
/// from `get_app_snapshot`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiEnvelope<'a> {
    pub seq: u64,
    pub at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    pub payload: &'a serde_json::Value,
}

/// Filter deciding which events an inbox receives.
pub type EventFilter = fn(&AppEvent) -> bool;

/// Ready-made inbox filters.
pub mod filters {
    use super::AppEvent;

    /// BooksActor: everything that triggers a one-shot LIVE fetch or a PAPER snapshot.
    pub fn books(e: &AppEvent) -> bool {
        matches!(
            e,
            AppEvent::SessionActivated { .. }
                | AppEvent::SessionEnded { .. }
                | AppEvent::InstrumentsLoaded { .. }
                | AppEvent::FeedReconnected { .. }
                | AppEvent::OrderFrameReceived(_)
                | AppEvent::OrderFrameUnreadable { .. }
                | AppEvent::ModeChanged { .. }
                | AppEvent::BooksRefreshRequested { .. }
                | AppEvent::AppOrderOutcome(_)
                | AppEvent::PaperCommitted { .. }
        )
    }

    /// PaperExchange: session (rollover check, margin calls need a session),
    /// instruments (re-resolve tokens).
    pub fn paper(e: &AppEvent) -> bool {
        matches!(
            e,
            AppEvent::SessionActivated { .. } | AppEvent::SessionEnded { .. } | AppEvent::InstrumentsLoaded { .. }
        )
    }

    /// Market data supervisor: connect on activation, stop on end, re-resolve on load.
    pub fn market(e: &AppEvent) -> bool {
        matches!(
            e,
            AppEvent::SessionActivated { .. } | AppEvent::SessionEnded { .. } | AppEvent::InstrumentsLoaded { .. }
        )
    }

    /// Instrument service: master contract check after activation.
    pub fn instruments(e: &AppEvent) -> bool {
        matches!(e, AppEvent::SessionActivated { .. })
    }

    /// Live order follow-up: frames resolve `unknown` outcomes.
    pub fn orders(e: &AppEvent) -> bool {
        matches!(e, AppEvent::OrderFrameReceived(_) | AppEvent::AppOrderOutcome(_))
    }

    /// Journal mirror: every kind that `journal::record_for_event` turns into a row.
    pub fn journal(e: &AppEvent) -> bool {
        crate::db::journal::is_journaled(e)
    }
}

struct InboxEntry {
    name: &'static str,
    filter: EventFilter,
    tx: mpsc::UnboundedSender<Arc<Envelope>>,
}

struct BusState {
    seq: u64,
    inboxes: Vec<InboxEntry>,
}

struct BusInner {
    clock: SharedClock,
    state: Mutex<BusState>,
    tx: broadcast::Sender<Arc<Envelope>>,
}

/// Cloneable handle to the event bus.
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<BusInner>,
}

impl EventBus {
    pub fn new(clock: SharedClock) -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self { inner: Arc::new(BusInner { clock, state: Mutex::new(BusState { seq: 0, inboxes: Vec::new() }), tx }) }
    }

    /// Publishes an event. Assigns the next `seq`, delivers to every matching
    /// inbox (lossless) and to the broadcast (best effort). Never blocks.
    pub fn publish(&self, mode: Option<Mode>, event: AppEvent) -> Arc<Envelope> {
        let mut state = self.inner.state.lock();
        state.seq += 1;
        let env = Arc::new(Envelope { seq: state.seq, at_ms: self.inner.clock.now_utc_ms(), mode, event });
        state.inboxes.retain(|inbox| {
            if (inbox.filter)(&env.event) {
                if inbox.tx.send(env.clone()).is_err() {
                    tracing::debug!(inbox = inbox.name, "inbox closed, removing");
                    return false;
                }
            }
            true
        });
        // No receivers is fine (for example in tests).
        let _ = self.inner.tx.send(env.clone());
        env
    }

    /// Shorthand for `publish(None, event)`.
    pub fn publish_global(&self, event: AppEvent) -> Arc<Envelope> {
        self.publish(None, event)
    }

    /// Publishes an alert (shown as a toast and journaled).
    pub fn alert(&self, mode: Option<Mode>, severity: Severity, title: impl Into<String>, detail: Option<String>) {
        let at_ms = self.inner.clock.now_utc_ms();
        self.publish(mode, AppEvent::Alert(AlertView { severity, title: title.into(), detail, at_ms }));
    }

    /// New best-effort receiver. Only events published after this call are seen.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Envelope>> {
        self.inner.tx.subscribe()
    }

    /// New lossless inbox receiving every later event that passes `filter`.
    pub fn inbox(&self, name: &'static str, filter: EventFilter) -> Inbox {
        let (tx, rx) = mpsc::unbounded_channel();
        self.inner.state.lock().inboxes.push(InboxEntry { name, filter, tx });
        Inbox { name, rx }
    }

    /// Highest `seq` published so far.
    pub fn last_seq(&self) -> u64 {
        self.inner.state.lock().seq
    }

    pub fn clock(&self) -> &SharedClock {
        &self.inner.clock
    }
}

/// Lossless receiver of filtered events.
pub struct Inbox {
    name: &'static str,
    rx: mpsc::UnboundedReceiver<Arc<Envelope>>,
}

impl Inbox {
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Next event, or `None` when the bus is gone.
    pub async fn recv(&mut self) -> Option<Arc<Envelope>> {
        self.rx.recv().await
    }

    /// Next event without waiting.
    pub fn try_recv(&mut self) -> Option<Arc<Envelope>> {
        self.rx.try_recv().ok()
    }

    /// Number of queued events (depth gauge for logs).
    pub fn depth(&self) -> usize {
        self.rx.len()
    }
}

/// True for the windows that receive UI events: `main` and `chart-<n>` (n is
/// one or more digits). The `kite-login` window never receives events.
pub fn is_ui_window(label: &str) -> bool {
    if label == "main" {
        return true;
    }
    match label.strip_prefix(crate::chart_windows::CHART_WINDOW_PREFIX) {
        Some(n) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

/// Event target filter of the UI emitter: listeners registered for any target
/// (the default of the JavaScript `listen`) and listeners bound to a UI window.
fn is_ui_target(target: &EventTarget) -> bool {
    match target {
        EventTarget::Any => true,
        EventTarget::AnyLabel { label }
        | EventTarget::Window { label }
        | EventTarget::Webview { label }
        | EventTarget::WebviewWindow { label } => is_ui_window(label),
        _ => false,
    }
}

/// Emits one UI event to every UI window (main and the chart windows).
///
/// One `emit_filter` call, not one `emit_to` per window: Tauri delivers an
/// event to every listener registered with the `Any` target whatever label it
/// was emitted to, so a per-window loop would deliver each frame once per open
/// window. The kite-login window has no event capability and so no listeners.
fn emit_to_ui_windows<S: Serialize + Clone>(app: &AppHandle, name: &str, payload: S) -> tauri::Result<()> {
    app.emit_filter(name, payload, is_ui_target)
}

/// Spawns the single UI emitter task. It forwards every UI-visible envelope to
/// the UI windows (`main` and every `chart-<n>`) as `{ seq, atMs, mode, payload }`
/// under the names in [`names`], keeps the window title in step with the mode,
/// and emits `ui:resync` when the broadcast receiver lagged.
///
/// Must be called before any actor publishes so nothing is missed.
pub fn spawn_ui_emitter(app: AppHandle, bus: &EventBus) -> tauri::async_runtime::JoinHandle<()> {
    let mut rx = bus.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(env) => {
                    if let AppEvent::ModeChanged { to, .. } = &env.event {
                        set_main_title(&app, *to);
                    }
                    if let Some((name, payload)) = env.event.ui_event() {
                        let frame = UiEnvelope { seq: env.seq, at_ms: env.at_ms, mode: env.mode, payload: &payload };
                        if let Err(e) = emit_to_ui_windows(&app, name, &frame) {
                            tracing::warn!(event = name, error = %e, "emit to UI failed");
                        }
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(skipped = n, "UI emitter lagged, asking the UI to resync");
                    let _ = emit_to_ui_windows(&app, names::UI_RESYNC, serde_json::json!({}));
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

/// Sets the main window title to `RustAlgo - LIVE` or `RustAlgo - PAPER`.
pub fn set_main_title(app: &AppHandle, mode: Mode) {
    if let Some(w) = app.get_webview_window("main") {
        if let Err(e) = w.set_title(&format!("{} - {}", crate::APP_NAME, mode.label())) {
            tracing::warn!(error = %e, "could not set window title");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;

    fn bus() -> EventBus {
        EventBus::new(Arc::new(FixedClock::new(1_000)))
    }

    #[tokio::test]
    async fn seq_is_monotonic_and_inboxes_are_filtered() {
        let bus = bus();
        let mut books = bus.inbox("books", filters::books);
        let mut all = bus.subscribe();

        bus.publish(Some(Mode::Live), AppEvent::ModeChanged { from: Mode::Paper, to: Mode::Live });
        bus.publish(None, AppEvent::Ticks(vec![]));
        bus.publish(None, AppEvent::FeedReconnected { connection: 2 });

        let a = all.recv().await.unwrap();
        let b = all.recv().await.unwrap();
        let c = all.recv().await.unwrap();
        assert_eq!((a.seq, b.seq, c.seq), (1, 2, 3));
        assert_eq!(a.at_ms, 1_000);
        assert_eq!(bus.last_seq(), 3);

        // Books inbox gets the mode change and the reconnect, not the ticks.
        assert_eq!(books.recv().await.unwrap().kind(), "ModeChanged");
        assert_eq!(books.recv().await.unwrap().kind(), "FeedReconnected");
        assert!(books.try_recv().is_none());
    }

    #[tokio::test]
    async fn closed_inbox_is_dropped() {
        let bus = bus();
        let inbox = bus.inbox("tmp", |_| true);
        drop(inbox);
        bus.publish(None, AppEvent::Ticks(vec![]));
        assert_eq!(bus.inner.state.lock().inboxes.len(), 0);
    }

    #[test]
    fn ui_windows_are_main_and_numbered_chart_windows() {
        for ok in ["main", "chart-1", "chart-8", "chart-12"] {
            assert!(is_ui_window(ok), "{ok}");
        }
        for no in ["kite-login", "chart-", "chart-x", "charts-1", "chart-1a", "Main", ""] {
            assert!(!is_ui_window(no), "{no}");
        }
        assert!(is_ui_target(&EventTarget::Any));
        assert!(is_ui_target(&EventTarget::webview_window("chart-2")));
        assert!(is_ui_target(&EventTarget::labeled("main")));
        assert!(!is_ui_target(&EventTarget::webview_window("kite-login")));
        assert!(!is_ui_target(&EventTarget::App));
    }

    #[test]
    fn ui_names_cover_visible_events() {
        let (name, payload) =
            AppEvent::ModeChanged { from: Mode::Live, to: Mode::Paper }.ui_event().expect("visible");
        assert_eq!(name, "mode:changed");
        assert_eq!(payload, serde_json::json!({ "mode": "paper" }));
        assert!(AppEvent::SessionActivated { generation: 1, origin: ActivationOrigin::Login }.ui_event().is_none());
        let env = UiEnvelope { seq: 7, at_ms: 9, mode: None, payload: &payload };
        assert_eq!(serde_json::to_value(env).unwrap(), serde_json::json!({ "seq": 7, "atMs": 9, "payload": { "mode": "paper" } }));
    }
}
