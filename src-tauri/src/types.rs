//! IPC types shared with the frontend (spec section 12).
//!
//! Every type here is serialised with camelCase field names. `src/lib/types.ts`
//! mirrors this file one to one; change both together.
//!
//! Money and prices are integer paise (`i64`), field names end in `Paise`.
//! Times are UTC epoch milliseconds, field names end in `Ms`.
//! Optional values are omitted from the JSON when absent (TypeScript `field?: T`),
//! so the UI can show `--` for a missing value and never a fake zero.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::money::Paise;

// ---------------------------------------------------------------------------
// Mode
// ---------------------------------------------------------------------------

/// Trading mode. LIVE is the default on every launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Live,
    Paper,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Live => "live",
            Mode::Paper => "paper",
        }
    }

    /// Upper-case word used in the window title and on screen.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Live => "LIVE",
            Mode::Paper => "PAPER",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "live" => Some(Mode::Live),
            "paper" => Some(Mode::Paper),
            _ => None,
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Payload of `mode:changed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeView {
    pub mode: Mode,
}

// ---------------------------------------------------------------------------
// Common small shapes
// ---------------------------------------------------------------------------

/// Reply of commands that start background work (`{ started: true }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub started: bool,
}

impl Started {
    pub const YES: Started = Started { started: true };
}

/// An instrument in OpenAlgo identity: `(symbol, exchange)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentRef {
    pub symbol: String,
    pub exchange: String,
}

/// Severity used by alerts and journal rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    #[default]
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Critical => "critical",
        }
    }

    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "info" => Some(Severity::Info),
            "warning" => Some(Severity::Warning),
            "critical" => Some(Severity::Critical),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Session and broker configuration
// ---------------------------------------------------------------------------

/// Kite session state machine (spec section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    #[default]
    LoggedOut,
    /// The Kite login window is open.
    LoggingIn,
    /// The request token is being exchanged for an access token.
    Exchanging,
    /// A stored token exists but could not be verified (timeout, 429, 5xx, network).
    Unverified,
    Active,
    Expired,
}

/// Session as shown to the UI. Never contains the access token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub state: SessionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_shortname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker: Option<String>,
    #[serde(default)]
    pub exchanges: Vec<String>,
    #[serde(default)]
    pub products: Vec<String>,
    #[serde(default)]
    pub order_types: Vec<String>,
    /// Kite `login_time` as sent ("YYYY-MM-DD HH:MM:SS", IST).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    /// Increments on every login, logout, expiry and credential change.
    pub generation: u64,
    /// Readable status sentence (for example why the session is unverified).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Broker configuration as shown to the UI. The API secret is never returned:
/// only whether it is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrokerConfigView {
    /// First 6 characters plus `********`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_masked: Option<String>,
    pub api_key_set: bool,
    pub api_secret_set: bool,
    pub redirect_url: String,
    pub default_redirect_url: String,
}

/// Arguments of `save_broker_config`. Blank `apiSecret` keeps the saved value.
/// `Debug` is written by hand: the secret prints only as set or unset.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBrokerConfig {
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub api_secret: Option<String>,
    pub redirect_url: String,
    #[serde(default)]
    pub confirm_end_session: Option<bool>,
}

impl std::fmt::Debug for SaveBrokerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveBrokerConfig")
            .field("api_key", &self.api_key.as_deref().map(crate::db::settings::mask_api_key))
            .field("api_secret", &if self.api_secret.as_deref().is_some_and(|s| !s.is_empty()) { "set" } else { "unset" })
            .field("redirect_url", &self.redirect_url)
            .field("confirm_end_session", &self.confirm_end_session)
            .finish()
    }
}

// ---------------------------------------------------------------------------
// Instruments (master contract)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum InstrumentsState {
    #[default]
    Never,
    Running,
    Ready,
    Failed,
}

/// Fresh means the last successful load happened today (IST) at or after 08:30 IST.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Freshness {
    Fresh,
    BeforeCutoffToday,
    PreviousDay,
    #[default]
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadPhase {
    Downloading,
    Parsing,
    Saving,
    Indexing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadProgress {
    pub phase: LoadPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeCount {
    pub exchange: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipCount {
    pub reason: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentsStatus {
    pub state: InstrumentsState,
    pub freshness: Freshness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_at_ms: Option<i64>,
    /// Duration of the last successful load in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
    #[serde(default)]
    pub counts_by_exchange: Vec<ExchangeCount>,
    #[serde(default)]
    pub skipped: Vec<SkipCount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<LoadProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One instrument as returned by search and `get_dashboard_instrument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolRow {
    pub symbol: String,
    pub exchange: String,
    pub brsymbol: String,
    pub brexchange: String,
    pub token: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// ISO date `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike_text: Option<String>,
    pub lot_size: i64,
    /// Absent when the tick is not a whole number of paise (CDS, BCD).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_size_paise: Option<Paise>,
    pub instrument_type: String,
    pub tradable: bool,
}

// ---------------------------------------------------------------------------
// Market data
// ---------------------------------------------------------------------------

/// Kite WebSocket mode. Ordered: `Ltp < Quote < Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MdMode {
    Ltp,
    Quote,
    Full,
}

impl MdMode {
    /// Word used in the Kite WebSocket `mode` message.
    pub fn kite_word(self) -> &'static str {
        match self {
            MdMode::Ltp => "ltp",
            MdMode::Quote => "quote",
            MdMode::Full => "full",
        }
    }
}

/// Who wants a token subscribed. A token stays subscribed while it has an owner.
///
/// JSON: unit variants are strings (`"dashboardView"`, `"positions"`, `"quotePanel"`);
/// `PaperOrder` is `{ "paperOrder": "<order id>" }` and is only used inside Rust
/// (the UI may not subscribe on behalf of a paper order).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubscriptionOwner {
    DashboardView,
    PaperOrder(String),
    Positions,
    QuotePanel,
}

impl SubscriptionOwner {
    /// True for owners the UI may pass to `md_subscribe`.
    pub fn ui_allowed(&self) -> bool {
        !matches!(self, SubscriptionOwner::PaperOrder(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionView {
    pub symbol: String,
    pub exchange: String,
    pub token: u32,
    /// Effective mode: the highest mode requested by any owner.
    pub mode: MdMode,
    pub owners: Vec<SubscriptionOwner>,
}

/// WebSocket supervisor state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MdState {
    #[default]
    Idle,
    Connecting,
    Live,
    Backoff,
    AuthRejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MdStatus {
    pub state: MdState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected_at_ms: Option<i64>,
    pub reconnect_attempt: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_frame_at_ms: Option<i64>,
    pub subscription_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// One depth level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    pub price_paise: Paise,
    pub quantity: i64,
    pub orders: i64,
}

/// Five bids and five offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Depth {
    pub buy: Vec<Level>,
    pub sell: Vec<Level>,
}

/// Latest merged market values for one token (LatestStore slot), payload of `md:ticks`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TickView {
    pub symbol: String,
    pub exchange: String,
    pub token: u32,
    /// Highest packet mode seen for this token.
    pub mode: MdMode,
    pub ltp_paise: Paise,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_paise: Option<Paise>,
    /// Previous close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_paise: Option<Paise>,
    /// Percent change against the previous close (display only, not money).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trade_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi_day_high: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi_day_low: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Depth>,
    pub received_at_ms: i64,
    /// True when the last price is older than 10 s.
    pub stale: bool,
}

/// One REST quote (`GET /quote`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteView {
    pub symbol: String,
    pub exchange: String,
    pub token: u32,
    pub ltp_paise: Paise,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_change_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower_circuit_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper_circuit_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi_day_high: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi_day_low: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_trade_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Depth>,
}

/// One REST LTP (`GET /quote/ltp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LtpView {
    pub symbol: String,
    pub exchange: String,
    pub ltp_paise: Paise,
}

/// Kite historical intervals (historical.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistoryInterval {
    #[serde(rename = "minute")]
    Minute,
    #[serde(rename = "3minute")]
    Minute3,
    #[serde(rename = "5minute")]
    Minute5,
    #[serde(rename = "10minute")]
    Minute10,
    #[serde(rename = "15minute")]
    Minute15,
    #[serde(rename = "30minute")]
    Minute30,
    #[serde(rename = "60minute")]
    Minute60,
    #[serde(rename = "day")]
    Day,
}

impl HistoryInterval {
    /// Path segment used in `/instruments/historical/{token}/{interval}`.
    pub fn kite_word(self) -> &'static str {
        match self {
            HistoryInterval::Minute => "minute",
            HistoryInterval::Minute3 => "3minute",
            HistoryInterval::Minute5 => "5minute",
            HistoryInterval::Minute10 => "10minute",
            HistoryInterval::Minute15 => "15minute",
            HistoryInterval::Minute30 => "30minute",
            HistoryInterval::Minute60 => "60minute",
            HistoryInterval::Day => "day",
        }
    }
}

/// One candle. `t` is the candle start in UTC epoch ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candle {
    pub t: i64,
    pub o_paise: Paise,
    pub h_paise: Paise,
    pub l_paise: Paise,
    pub c_paise: Paise,
    pub v: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oi: Option<i64>,
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    #[serde(rename = "BUY")]
    Buy,
    #[serde(rename = "SELL")]
    Sell,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Buy => "BUY",
            Action::Sell => "SELL",
        }
    }

    pub fn parse(s: &str) -> Option<Action> {
        match s {
            "BUY" => Some(Action::Buy),
            "SELL" => Some(Action::Sell),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PriceType {
    #[serde(rename = "MARKET")]
    Market,
    #[serde(rename = "LIMIT")]
    Limit,
    #[serde(rename = "SL")]
    Sl,
    #[serde(rename = "SL-M")]
    SlM,
}

impl PriceType {
    /// Same word as Kite's `order_type`.
    pub fn as_str(self) -> &'static str {
        match self {
            PriceType::Market => "MARKET",
            PriceType::Limit => "LIMIT",
            PriceType::Sl => "SL",
            PriceType::SlM => "SL-M",
        }
    }

    pub fn parse(s: &str) -> Option<PriceType> {
        match s {
            "MARKET" => Some(PriceType::Market),
            "LIMIT" => Some(PriceType::Limit),
            "SL" => Some(PriceType::Sl),
            "SL-M" => Some(PriceType::SlM),
            _ => None,
        }
    }

    pub fn needs_price(self) -> bool {
        matches!(self, PriceType::Limit | PriceType::Sl)
    }

    pub fn needs_trigger(self) -> bool {
        matches!(self, PriceType::Sl | PriceType::SlM)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Product {
    #[serde(rename = "MIS")]
    Mis,
    #[serde(rename = "NRML")]
    Nrml,
    #[serde(rename = "CNC")]
    Cnc,
}

impl Product {
    pub fn as_str(self) -> &'static str {
        match self {
            Product::Mis => "MIS",
            Product::Nrml => "NRML",
            Product::Cnc => "CNC",
        }
    }

    pub fn parse(s: &str) -> Option<Product> {
        match s {
            "MIS" => Some(Product::Mis),
            "NRML" => Some(Product::Nrml),
            "CNC" => Some(Product::Cnc),
            _ => None,
        }
    }
}

/// Order request in OpenAlgo shape (spec section 8). `quantity` is in units;
/// for MCX it is in lots, as Kite counts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderRequest {
    pub symbol: String,
    pub exchange: String,
    pub action: Action,
    pub quantity: i64,
    pub price_type: PriceType,
    pub product: Product,
    /// Required for LIMIT and SL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_paise: Option<Paise>,
    /// Required for SL and SL-M.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_price_paise: Option<Paise>,
}

/// Changes accepted by `modify_order`. Absent fields keep their current value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrderChanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_type: Option<PriceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_price_paise: Option<Paise>,
}

/// Outcome of a place, modify or cancel (spec section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceOutcome {
    /// The broker or paper engine accepted the request.
    Accepted,
    /// Refused with a reason (Kite error or paper validation).
    Rejected,
    /// The request never left the app (connect error, local refusal before send).
    NotSent,
    /// Sent, but the result is not known (timeout after send, 5xx, unreadable body).
    Unknown,
}

impl PlaceOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceOutcome::Accepted => "accepted",
            PlaceOutcome::Rejected => "rejected",
            PlaceOutcome::NotSent => "notSent",
            PlaceOutcome::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceResult {
    pub outcome: PlaceOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<String>,
    /// App tag (`RAMT` + 8 base36 characters). Empty for modify or cancel of an
    /// order the app did not place.
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_type: Option<String>,
}

/// Payload of `order:update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderUpdateView {
    pub mode: Mode,
    pub order_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    pub symbol: String,
    pub exchange: String,
    pub action: Action,
    pub quantity: i64,
    pub filled_quantity: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_price_paise: Option<Paise>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_message: Option<String>,
    pub at_ms: i64,
}

// ---------------------------------------------------------------------------
// Books
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BookView {
    Funds,
    Orders,
    Trades,
    Positions,
    Holdings,
}

impl BookView {
    pub const ALL: [BookView; 5] =
        [BookView::Funds, BookView::Orders, BookView::Trades, BookView::Positions, BookView::Holdings];

    pub fn as_str(self) -> &'static str {
        match self {
            BookView::Funds => "funds",
            BookView::Orders => "orders",
            BookView::Trades => "trades",
            BookView::Positions => "positions",
            BookView::Holdings => "holdings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BookSource {
    #[serde(rename = "Zerodha")]
    Zerodha,
    #[serde(rename = "Paper engine")]
    PaperEngine,
}

impl BookSource {
    pub fn for_mode(mode: Mode) -> BookSource {
        match mode {
            Mode::Live => BookSource::Zerodha,
            Mode::Paper => BookSource::PaperEngine,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BookStatus {
    Ok,
    /// The last fetch failed; `data` is the last good data and `ageMs` its age.
    Unavailable,
}

/// One margin segment (Kite `equity` or `commodity`). Missing values stay absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FundsSegmentView {
    /// Kite `net`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_margin_paise: Option<Paise>,
    /// Kite `available.live_balance`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_cash_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_balance_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collateral_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debits_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_premium_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m2m_realised_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m2m_unrealised_paise: Option<Paise>,
}

/// Funds view. LIVE fills `equity` and `commodity` (MCX uses commodity).
/// PAPER fills `equity` with the paper account in the same shape and also `paper`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FundsView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equity: Option<FundsSegmentView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commodity: Option<FundsSegmentView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<PaperAccountView>,
}

/// Orderbook row (LIVE from `GET /orders`, PAPER from `paper_orders`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderRow {
    pub order_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_order_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// True when the tag shows the app placed this order.
    pub app_order: bool,
    pub symbol: String,
    pub exchange: String,
    pub brsymbol: String,
    pub brexchange: String,
    /// False when the Kite row could not be mapped to an OpenAlgo symbol;
    /// `symbol` then holds Kite's tradingsymbol.
    pub symbol_mapped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<u32>,
    pub action: Action,
    pub quantity: i64,
    pub filled_quantity: i64,
    pub pending_quantity: i64,
    pub cancelled_quantity: i64,
    /// Kite `order_type` word (MARKET, LIMIT, SL, SL-M).
    pub price_type: String,
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variety: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_price_paise: Option<Paise>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modify_count: Option<i64>,
    /// True while Modify and Cancel are allowed (OPEN, TRIGGER PENDING, *PENDING).
    pub working: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRow {
    pub trade_id: String,
    pub order_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_order_id: Option<String>,
    pub symbol: String,
    pub exchange: String,
    pub brsymbol: String,
    pub brexchange: String,
    pub symbol_mapped: bool,
    pub action: Action,
    pub quantity: i64,
    pub price_paise: Paise,
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionRow {
    /// Stable row key `mode:exchange:symbol:product`, also used by `books:mtm`.
    pub key: String,
    pub symbol: String,
    pub exchange: String,
    pub brsymbol: String,
    pub brexchange: String,
    pub symbol_mapped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<u32>,
    pub product: String,
    pub net_qty: i64,
    pub overnight_qty: i64,
    pub multiplier: i64,
    pub buy_qty: i64,
    pub sell_qty: i64,
    pub buy_value_paise: Paise,
    pub sell_value_paise: Paise,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_avg_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_avg_paise: Option<Paise>,
    /// Average price of the open net quantity (display only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_price_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ltp_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnl_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realised_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrealised_paise: Option<Paise>,
    /// True when a paper MCX row uses the fallback multiplier 1 ("multiplier not set").
    #[serde(default)]
    pub multiplier_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldingRow {
    pub symbol: String,
    pub exchange: String,
    pub brsymbol: String,
    pub brexchange: String,
    pub symbol_mapped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isin: Option<String>,
    pub quantity: i64,
    pub t1_quantity: i64,
    pub average_price_paise: Paise,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ltp_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnl_paise: Option<Paise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_change_paise: Option<Paise>,
    /// Percent (display only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_change_pct: Option<f64>,
}

/// Book data; the variant always matches `BookSnapshot.view`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BookData {
    Funds(FundsView),
    Orders(Vec<OrderRow>),
    Trades(Vec<TradeRow>),
    Positions(Vec<PositionRow>),
    Holdings(Vec<HoldingRow>),
}

impl BookData {
    /// Empty data for a view (used only before the first fetch, with status unavailable).
    pub fn empty(view: BookView) -> BookData {
        match view {
            BookView::Funds => BookData::Funds(FundsView::default()),
            BookView::Orders => BookData::Orders(Vec::new()),
            BookView::Trades => BookData::Trades(Vec::new()),
            BookView::Positions => BookData::Positions(Vec::new()),
            BookView::Holdings => BookData::Holdings(Vec::new()),
        }
    }
}

/// One versioned snapshot per (mode, view); payload of `books:snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSnapshot {
    pub mode: Mode,
    pub view: BookView,
    /// Increments on every new snapshot for this (mode, view).
    pub version: u64,
    pub as_of_ms: i64,
    pub source: BookSource,
    pub status: BookStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Age of `data` when status is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_ms: Option<i64>,
    pub data: BookData,
}

/// One row of `books:mtm`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmRow {
    pub key: String,
    pub ltp_paise: Paise,
    pub pnl_paise: Paise,
    pub unrealised_paise: Paise,
}

/// Payload of `books:mtm`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmUpdate {
    pub mode: Mode,
    pub rows: Vec<MtmRow>,
}

// ---------------------------------------------------------------------------
// Paper account
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperAccountView {
    pub capital_paise: Paise,
    pub used_margin_paise: Paise,
    pub realised_total_paise: Paise,
    pub unrealised_paise: Paise,
    /// `capital + realised_total - used_margin - max(0, -unrealised)`.
    pub available_paise: Paise,
    pub account_epoch: i64,
    /// IST trading day `YYYY-MM-DD`.
    pub current_trading_day: String,
    /// Always "not calculated in Phase 1".
    pub charges_note: String,
    pub slippage_ticks: i64,
    pub latency_ms: i64,
    pub updated_at_ms: i64,
}

// ---------------------------------------------------------------------------
// Journal, alerts, snapshot
// ---------------------------------------------------------------------------

/// One journal row; payload of `journal:appended`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub seq: i64,
    pub at_ms: i64,
    /// `YYYY-MM-DD HH:MM:SS` in IST.
    pub at_ist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    pub kind: String,
    pub severity: Severity,
    pub source: String,
    pub message: String,
    /// Structured details (never secrets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

/// Payload of `alert`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertView {
    pub severity: Severity,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at_ms: i64,
}

/// Reply of `get_app_snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub session: SessionView,
    pub instruments: InstrumentsStatus,
    pub md: MdStatus,
    pub mode: Mode,
    pub broker_config: BrokerConfigView,
    /// Highest event `seq` published before this snapshot was taken. The UI drops
    /// any event with `seq <= lastSeq`.
    pub last_seq: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enums_use_spec_words() {
        assert_eq!(serde_json::to_value(Mode::Paper).unwrap(), "paper");
        assert_eq!(serde_json::to_value(SessionState::LoggedOut).unwrap(), "loggedOut");
        assert_eq!(serde_json::to_value(MdState::AuthRejected).unwrap(), "authRejected");
        assert_eq!(serde_json::to_value(Freshness::BeforeCutoffToday).unwrap(), "beforeCutoffToday");
        assert_eq!(serde_json::to_value(PriceType::SlM).unwrap(), "SL-M");
        assert_eq!(serde_json::to_value(PlaceOutcome::NotSent).unwrap(), "notSent");
        assert_eq!(serde_json::to_value(BookSource::PaperEngine).unwrap(), "Paper engine");
        assert_eq!(serde_json::to_value(HistoryInterval::Minute3).unwrap(), "3minute");
        assert_eq!(serde_json::to_value(SubscriptionOwner::DashboardView).unwrap(), "dashboardView");
        assert_eq!(
            serde_json::to_value(SubscriptionOwner::PaperOrder("PAPER-20261210-000001".into())).unwrap(),
            serde_json::json!({ "paperOrder": "PAPER-20261210-000001" })
        );
        assert!(MdMode::Ltp < MdMode::Quote && MdMode::Quote < MdMode::Full);
    }

    #[test]
    fn order_request_reads_camel_case_and_omits_absent() {
        let req: OrderRequest = serde_json::from_value(serde_json::json!({
            "symbol": "CRUDEOIL18DEC26FUT", "exchange": "MCX", "action": "BUY", "quantity": 1,
            "priceType": "LIMIT", "product": "NRML", "pricePaise": 512300
        }))
        .unwrap();
        assert_eq!(req.price_paise, Some(512300));
        assert_eq!(req.trigger_price_paise, None);
        let back = serde_json::to_value(&req).unwrap();
        assert!(back.get("triggerPricePaise").is_none());
        assert_eq!(back["priceType"], "LIMIT");
    }

    #[test]
    fn book_snapshot_data_is_untagged() {
        let snap = BookSnapshot {
            mode: Mode::Live,
            view: BookView::Orders,
            version: 1,
            as_of_ms: 1,
            source: BookSource::Zerodha,
            status: BookStatus::Ok,
            error: None,
            age_ms: None,
            data: BookData::Orders(vec![]),
        };
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["data"], serde_json::json!([]));
        assert_eq!(v["source"], "Zerodha");
    }
}
