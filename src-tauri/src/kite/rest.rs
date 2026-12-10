//! Typed Kite REST endpoints (owner: AGENT KITE).
//!
//! Raw Kite response shapes live here, decoded straight into paise with the
//! `money` serde helpers. Mapping to IPC types (OpenAlgo symbols, `OrderRow`
//! and friends) happens in `books::live` and `market`.
//!
//! Every method takes the `KiteAuth` explicitly (callers get it from
//! `SessionHandle::auth`) and returns a classified [`KiteError`]. Nothing here
//! retries or polls. Endpoints and fields follow the offline Kite docs
//! (user.md, orders.md, portfolio.md, market-quotes.md, historical.md, margins.md).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::clock::parse_ist_datetime;
use crate::money::{self, Paise};
use crate::types::{Candle, Depth, HistoryInterval, Level, QuoteView};

use super::client::{timeouts, KiteError, KiteRequest};
use super::{KiteAuth, KiteClient};

// ---------------------------------------------------------------------------
// Session and user
// ---------------------------------------------------------------------------

/// `POST /session/token` data. `enctoken`, `public_token` and `refresh_token`
/// are deliberately not captured. `Debug` hides the access token.
#[derive(Clone, Deserialize)]
pub struct KiteSessionData {
    pub user_id: String,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub user_shortname: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub user_type: Option<String>,
    #[serde(default)]
    pub broker: Option<String>,
    #[serde(default)]
    pub exchanges: Vec<String>,
    #[serde(default)]
    pub products: Vec<String>,
    #[serde(default)]
    pub order_types: Vec<String>,
    pub api_key: String,
    pub access_token: String,
    #[serde(default)]
    pub login_time: Option<String>,
}

impl std::fmt::Debug for KiteSessionData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiteSessionData")
            .field("user_id", &self.user_id)
            .field("login_time", &self.login_time)
            .field("access_token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

/// `GET /user/profile` data.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteProfile {
    pub user_id: String,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub user_shortname: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub user_type: Option<String>,
    #[serde(default)]
    pub broker: Option<String>,
    #[serde(default)]
    pub exchanges: Vec<String>,
    #[serde(default)]
    pub products: Vec<String>,
    #[serde(default)]
    pub order_types: Vec<String>,
}

// ---------------------------------------------------------------------------
// Funds
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteAvailable {
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub cash: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub opening_balance: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub live_balance: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub intraday_payin: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub adhoc_margin: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub collateral: Option<Paise>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteUtilised {
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub debits: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub exposure: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub m2m_realised: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub m2m_unrealised: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub option_premium: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub payout: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub span: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub holding_sales: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub turnover: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub liquid_collateral: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub stock_collateral: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub delivery: Option<Paise>,
}

/// One segment of `GET /user/margins`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteSegmentMargins {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub net: Option<Paise>,
    #[serde(default)]
    pub available: KiteAvailable,
    #[serde(default)]
    pub utilised: KiteUtilised,
}

/// `GET /user/margins` data (both segments; MCX uses `commodity`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteMargins {
    #[serde(default)]
    pub equity: Option<KiteSegmentMargins>,
    #[serde(default)]
    pub commodity: Option<KiteSegmentMargins>,
}

// ---------------------------------------------------------------------------
// Orders, trades, positions, holdings
// ---------------------------------------------------------------------------

/// Order varieties the app can modify or cancel (orders.md glossary). Cover
/// orders (`co`) take different modify parameters and are left to Kite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderVariety {
    Regular,
    Amo,
    Iceberg,
    Auction,
}

impl OrderVariety {
    pub fn as_str(self) -> &'static str {
        match self {
            OrderVariety::Regular => "regular",
            OrderVariety::Amo => "amo",
            OrderVariety::Iceberg => "iceberg",
            OrderVariety::Auction => "auction",
        }
    }

    /// Reads Kite's `variety` field. A missing value means `regular`; `co` and
    /// unknown values are `None`.
    pub fn parse(v: Option<&str>) -> Option<OrderVariety> {
        match v.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("regular") => Some(OrderVariety::Regular),
            Some("amo") => Some(OrderVariety::Amo),
            Some("iceberg") => Some(OrderVariety::Iceberg),
            Some("auction") => Some(OrderVariety::Auction),
            Some(_) => None,
        }
    }
}

/// One row of `GET /orders` or `GET /orders/{id}` (order history).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KiteOrder {
    pub order_id: String,
    #[serde(default)]
    pub parent_order_id: Option<String>,
    #[serde(default)]
    pub exchange_order_id: Option<String>,
    #[serde(default)]
    pub placed_by: Option<String>,
    #[serde(default)]
    pub variety: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub status_message: Option<String>,
    pub tradingsymbol: String,
    pub exchange: String,
    #[serde(default)]
    pub instrument_token: Option<serde_json::Value>,
    pub transaction_type: String,
    pub order_type: String,
    pub product: String,
    #[serde(default)]
    pub validity: Option<String>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub trigger_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub average_price: Option<Paise>,
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub pending_quantity: i64,
    #[serde(default)]
    pub filled_quantity: i64,
    #[serde(default)]
    pub cancelled_quantity: i64,
    #[serde(default)]
    pub disclosed_quantity: i64,
    #[serde(default)]
    pub order_timestamp: Option<String>,
    #[serde(default)]
    pub exchange_timestamp: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub modified: Option<bool>,
}

/// One row of `GET /trades`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KiteTrade {
    pub trade_id: String,
    pub order_id: String,
    #[serde(default)]
    pub exchange_order_id: Option<String>,
    pub tradingsymbol: String,
    pub exchange: String,
    #[serde(default)]
    pub instrument_token: Option<serde_json::Value>,
    pub transaction_type: String,
    pub product: String,
    #[serde(deserialize_with = "money::serde_rupees::deserialize")]
    pub average_price: Paise,
    /// Filled quantity as in the JSON examples (orders.md). Preferred.
    #[serde(default)]
    pub quantity: Option<i64>,
    /// Filled quantity as named in the attribute table (orders.md). Fallback.
    #[serde(default)]
    pub filled: Option<i64>,
    #[serde(default)]
    pub fill_timestamp: Option<String>,
    #[serde(default)]
    pub order_timestamp: Option<String>,
    #[serde(default)]
    pub exchange_timestamp: Option<String>,
}

/// One row of `GET /portfolio/positions` (`net` or `day`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KitePosition {
    pub tradingsymbol: String,
    pub exchange: String,
    #[serde(default)]
    pub instrument_token: Option<u32>,
    pub product: String,
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub overnight_quantity: i64,
    #[serde(default = "one", deserialize_with = "de_lenient_i64")]
    pub multiplier: i64,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub average_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub close_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub last_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub value: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub pnl: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub m2m: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub unrealised: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub realised: Option<Paise>,
    #[serde(default)]
    pub buy_quantity: i64,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub buy_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub buy_value: Option<Paise>,
    #[serde(default)]
    pub sell_quantity: i64,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub sell_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub sell_value: Option<Paise>,
    #[serde(default)]
    pub day_buy_quantity: i64,
    #[serde(default)]
    pub day_sell_quantity: i64,
}

fn one() -> i64 {
    1
}

/// Integer that Kite may send as `100` or `100.0`; `null` gives 1.
fn de_lenient_i64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = Option::<f64>::deserialize(d)?;
    Ok(v.filter(|x| x.is_finite() && *x > 0.0).map(|x| x.round() as i64).unwrap_or(1))
}

/// `GET /portfolio/positions` data.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KitePositions {
    #[serde(default)]
    pub net: Vec<KitePosition>,
    #[serde(default)]
    pub day: Vec<KitePosition>,
}

/// One row of `GET /portfolio/holdings`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KiteHolding {
    pub tradingsymbol: String,
    pub exchange: String,
    #[serde(default)]
    pub instrument_token: Option<u32>,
    #[serde(default)]
    pub isin: Option<String>,
    #[serde(default)]
    pub product: Option<String>,
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub t1_quantity: i64,
    #[serde(default)]
    pub realised_quantity: i64,
    #[serde(default)]
    pub opening_quantity: i64,
    #[serde(default)]
    pub collateral_quantity: i64,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub average_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub last_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub close_price: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub pnl: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub day_change: Option<Paise>,
    /// Percent (display only, not money).
    #[serde(default)]
    pub day_change_percentage: Option<f64>,
}

/// Reply of place, modify and cancel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteOrderId {
    pub order_id: String,
}

/// Form parameters of `POST /orders/regular` (orders.md). Built by the order
/// router from a validated `OrderRequest` and its instrument row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KiteOrderParams {
    /// Kite tradingsymbol (`brsymbol`).
    pub tradingsymbol: String,
    /// Kite exchange (`brexchange`).
    pub exchange: String,
    /// BUY or SELL.
    pub transaction_type: String,
    /// MARKET, LIMIT, SL, SL-M.
    pub order_type: String,
    pub quantity: i64,
    /// MIS, NRML, CNC.
    pub product: String,
    pub price: Option<Paise>,
    pub trigger_price: Option<Paise>,
    /// Always DAY in Phase 1.
    pub validity: String,
    /// `AAMT` + 8 base36 characters.
    pub tag: String,
    /// `-1` (automatic) on MARKET and SL-M only.
    pub market_protection: Option<i32>,
}

impl KiteOrderParams {
    /// Form fields with prices as rupee strings (`money::paise_to_rupee_string`).
    pub fn to_form(&self) -> Vec<(&'static str, String)> {
        let mut f = vec![
            ("tradingsymbol", self.tradingsymbol.clone()),
            ("exchange", self.exchange.clone()),
            ("transaction_type", self.transaction_type.clone()),
            ("order_type", self.order_type.clone()),
            ("quantity", self.quantity.to_string()),
            ("product", self.product.clone()),
            ("validity", self.validity.clone()),
            ("tag", self.tag.clone()),
        ];
        if let Some(p) = self.price {
            f.push(("price", money::paise_to_rupee_string(p)));
        }
        if let Some(p) = self.trigger_price {
            f.push(("trigger_price", money::paise_to_rupee_string(p)));
        }
        if let Some(mp) = self.market_protection {
            f.push(("market_protection", mp.to_string()));
        }
        f
    }
}

impl KiteTrade {
    /// Filled quantity: `quantity`, falling back to `filled`.
    pub fn filled_quantity(&self) -> i64 {
        self.quantity.or(self.filled).unwrap_or(0)
    }
}

/// Form parameters of `PUT /orders/regular/{order_id}`. Absent fields are not sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KiteModifyParams {
    pub order_type: Option<String>,
    pub quantity: Option<i64>,
    pub price: Option<Paise>,
    pub trigger_price: Option<Paise>,
    pub validity: Option<String>,
    /// `-1` (automatic) when the new order type is MARKET or SL-M.
    pub market_protection: Option<i32>,
}

impl KiteModifyParams {
    /// Form fields with prices as rupee strings.
    pub fn to_form(&self) -> Vec<(&'static str, String)> {
        let mut f = Vec::new();
        if let Some(t) = &self.order_type {
            f.push(("order_type", t.clone()));
        }
        if let Some(q) = self.quantity {
            f.push(("quantity", q.to_string()));
        }
        if let Some(p) = self.price {
            f.push(("price", money::paise_to_rupee_string(p)));
        }
        if let Some(p) = self.trigger_price {
            f.push(("trigger_price", money::paise_to_rupee_string(p)));
        }
        if let Some(v) = &self.validity {
            f.push(("validity", v.clone()));
        }
        if let Some(mp) = self.market_protection {
            f.push(("market_protection", mp.to_string()));
        }
        f
    }
}

/// One order in the JSON body of `POST /margins/orders`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KiteMarginOrderParams {
    pub exchange: String,
    pub tradingsymbol: String,
    pub transaction_type: String,
    pub variety: String,
    pub product: String,
    pub order_type: String,
    pub quantity: i64,
    #[serde(serialize_with = "money::ser_rupees_opt")]
    pub price: Option<Paise>,
    #[serde(serialize_with = "money::ser_rupees_opt")]
    pub trigger_price: Option<Paise>,
}

/// One result of `POST /margins/orders`. `total` is what the paper engine blocks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteOrderMargin {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub tradingsymbol: Option<String>,
    #[serde(default)]
    pub exchange: Option<String>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub span: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub exposure: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub option_premium: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub additional: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub var: Option<Paise>,
    #[serde(deserialize_with = "money::serde_rupees::deserialize")]
    pub total: Paise,
}

/// `POST /margins/basket` data: `initial` (no spread benefit) and `final`
/// (with it). For a single order both are the same.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteBasketMargin {
    pub initial: KiteOrderMargin,
    #[serde(rename = "final")]
    pub final_margin: KiteOrderMargin,
}

// ---------------------------------------------------------------------------
// Quotes and history
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteOhlc {
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub open: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub high: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub low: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub close: Option<Paise>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteDepthLevel {
    #[serde(deserialize_with = "money::serde_rupees::deserialize")]
    pub price: Paise,
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub orders: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteDepth {
    #[serde(default)]
    pub buy: Vec<KiteDepthLevel>,
    #[serde(default)]
    pub sell: Vec<KiteDepthLevel>,
}

/// One value of `GET /quote` (keyed by `EXCHANGE:TRADINGSYMBOL`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct KiteQuote {
    pub instrument_token: u32,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub last_trade_time: Option<String>,
    #[serde(deserialize_with = "money::serde_rupees::deserialize")]
    pub last_price: Paise,
    #[serde(default)]
    pub last_quantity: Option<i64>,
    #[serde(default)]
    pub volume: Option<i64>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub average_price: Option<Paise>,
    #[serde(default)]
    pub buy_quantity: Option<i64>,
    #[serde(default)]
    pub sell_quantity: Option<i64>,
    #[serde(default)]
    pub ohlc: KiteOhlc,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub net_change: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub lower_circuit_limit: Option<Paise>,
    #[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub upper_circuit_limit: Option<Paise>,
    /// Kite sends OI as a float; whole contracts in practice.
    #[serde(default)]
    pub oi: Option<f64>,
    #[serde(default)]
    pub oi_day_high: Option<f64>,
    #[serde(default)]
    pub oi_day_low: Option<f64>,
    #[serde(default)]
    pub depth: Option<KiteDepth>,
}

/// One value of `GET /quote/ltp`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct KiteLtp {
    pub instrument_token: u32,
    #[serde(deserialize_with = "money::serde_rupees::deserialize")]
    pub last_price: Paise,
}

/// `GET /instruments/historical/...` data: candles as arrays
/// `[timestamp, open, high, low, close, volume, oi?]` (historical.md).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
pub struct KiteHistorical {
    #[serde(default)]
    pub candles: Vec<Vec<serde_json::Value>>,
}

// ---------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Conversions to IPC shapes (used by the market facade)
// ---------------------------------------------------------------------------

fn depth_view(d: &KiteDepth) -> Depth {
    let level = |l: &KiteDepthLevel| Level { price_paise: l.price, quantity: l.quantity, orders: l.orders };
    Depth { buy: d.buy.iter().map(level).collect(), sell: d.sell.iter().map(level).collect() }
}

fn oi_value(v: Option<f64>) -> Option<i64> {
    v.filter(|x| x.is_finite()).map(|x| x.round() as i64)
}

impl KiteQuote {
    /// `QuoteView` for an instrument identified in OpenAlgo format.
    pub fn to_quote_view(&self, symbol: &str, exchange: &str) -> QuoteView {
        QuoteView {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            token: self.instrument_token,
            ltp_paise: self.last_price,
            last_quantity: self.last_quantity,
            average_price_paise: self.average_price,
            volume: self.volume,
            buy_quantity: self.buy_quantity,
            sell_quantity: self.sell_quantity,
            open_paise: self.ohlc.open,
            high_paise: self.ohlc.high,
            low_paise: self.ohlc.low,
            close_paise: self.ohlc.close,
            net_change_paise: self.net_change,
            lower_circuit_paise: self.lower_circuit_limit,
            upper_circuit_paise: self.upper_circuit_limit,
            oi: oi_value(self.oi),
            oi_day_high: oi_value(self.oi_day_high),
            oi_day_low: oi_value(self.oi_day_low),
            last_trade_time_ms: self.last_trade_time.as_deref().and_then(parse_ist_datetime),
            timestamp_ms: self.timestamp.as_deref().and_then(parse_ist_datetime),
            depth: self.depth.as_ref().map(depth_view),
        }
    }
}

/// Parses a Kite candle timestamp (`2017-12-15T09:15:00+0530`) to UTC epoch ms.
pub fn parse_candle_time(v: &serde_json::Value) -> Option<i64> {
    let s = v.as_str()?;
    chrono::DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z")
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(s))
        .ok()
        .map(|d| d.timestamp_millis())
        .or_else(|| parse_ist_datetime(s))
}

fn candle_price(v: Option<&serde_json::Value>) -> Option<Paise> {
    v.and_then(|x| x.as_f64()).and_then(money::rupees_f64_to_paise)
}

impl KiteHistorical {
    /// Candles in paise. Malformed records are skipped (never a fake zero).
    pub fn to_candles(&self) -> Vec<Candle> {
        self.candles
            .iter()
            .filter_map(|c| {
                Some(Candle {
                    t: parse_candle_time(c.first()?)?,
                    o_paise: candle_price(c.get(1))?,
                    h_paise: candle_price(c.get(2))?,
                    l_paise: candle_price(c.get(3))?,
                    c_paise: candle_price(c.get(4))?,
                    v: c.get(5).and_then(|x| x.as_f64()).map(|x| x.round() as i64).unwrap_or(0),
                    oi: c.get(6).and_then(|x| x.as_f64()).map(|x| x.round() as i64),
                })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------

/// Kite's maximum instruments per `GET /quote` call.
pub const QUOTE_MAX_KEYS: usize = 500;
/// Kite's maximum instruments per `GET /quote/ltp` call.
pub const LTP_MAX_KEYS: usize = 1000;

impl KiteClient {
    /// `POST /session/token` (form `api_key`, `request_token`, `checksum`; 15 s;
    /// never retried). No `Authorization` header.
    pub async fn create_session(
        &self,
        api_key: &str,
        request_token: &str,
        checksum: &str,
    ) -> Result<KiteSessionData, KiteError> {
        let req = KiteRequest::post("/session/token")
            .form(vec![
                ("api_key", api_key.to_string()),
                ("request_token", request_token.to_string()),
                ("checksum", checksum.to_string()),
            ])
            .timeout(timeouts::SESSION_TOKEN);
        self.send(req, None).await
    }

    /// `DELETE /session/token?api_key=..&access_token=..` (10 s).
    pub async fn delete_session(&self, auth: &KiteAuth) -> Result<(), KiteError> {
        let req = KiteRequest::delete("/session/token")
            .query("api_key", auth.api_key.clone())
            .query("access_token", auth.access_token.as_str().to_string());
        let _: serde_json::Value = self.send(req, None).await?;
        Ok(())
    }

    /// `GET /user/profile` (10 s). Also used to confirm a suspected dead session.
    pub async fn profile(&self, auth: &KiteAuth) -> Result<KiteProfile, KiteError> {
        self.send(KiteRequest::get("/user/profile"), Some(auth)).await
    }

    /// `GET /user/margins` (both segments).
    pub async fn margins(&self, auth: &KiteAuth) -> Result<KiteMargins, KiteError> {
        self.send(KiteRequest::get("/user/margins"), Some(auth)).await
    }

    /// `GET /instruments` (120 s total, 10 s connect). Returns the raw body; the
    /// caller decompresses gzip (header or `1F 8B` magic) and parses CSV.
    pub async fn instruments_dump(
        &self,
        auth: &KiteAuth,
        on_progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Vec<u8>, KiteError> {
        let req = KiteRequest::get("/instruments").timeout(timeouts::INSTRUMENTS_TOTAL);
        self.send_raw(req, Some(auth), on_progress).await
    }

    /// `GET /quote?i=EXCHANGE:TRADINGSYMBOL...` (up to 500 keys per call,
    /// URL-encoded; shared 1 per second limiter). More keys are split into
    /// several calls, each waiting for the limiter.
    pub async fn quote(&self, auth: &KiteAuth, keys: &[String]) -> Result<HashMap<String, KiteQuote>, KiteError> {
        let mut out = HashMap::new();
        for chunk in keys.chunks(QUOTE_MAX_KEYS) {
            self.quote_limiter().acquire().await;
            let mut req = KiteRequest::get("/quote");
            for k in chunk {
                req = req.query("i", k.clone());
            }
            let part: HashMap<String, KiteQuote> = self.send(req, Some(auth)).await?;
            out.extend(part);
        }
        Ok(out)
    }

    /// `GET /quote/ltp?i=...` (shared 1 per second limiter).
    pub async fn ltp(&self, auth: &KiteAuth, keys: &[String]) -> Result<HashMap<String, KiteLtp>, KiteError> {
        let mut out = HashMap::new();
        for chunk in keys.chunks(LTP_MAX_KEYS) {
            self.quote_limiter().acquire().await;
            let mut req = KiteRequest::get("/quote/ltp");
            for k in chunk {
                req = req.query("i", k.clone());
            }
            let part: HashMap<String, KiteLtp> = self.send(req, Some(auth)).await?;
            out.extend(part);
        }
        Ok(out)
    }

    /// `GET /instruments/historical/{token}/{interval}?from=..&to=..&oi=1`
    /// (`from` and `to` are IST `YYYY-MM-DD HH:MM:SS`; 3 per second limiter).
    pub async fn historical(
        &self,
        auth: &KiteAuth,
        token: u32,
        interval: HistoryInterval,
        from: &str,
        to: &str,
    ) -> Result<KiteHistorical, KiteError> {
        self.history_limiter().acquire().await;
        let req = KiteRequest::get(format!("/instruments/historical/{token}/{}", interval.kite_word()))
            .query("from", from.to_string())
            .query("to", to.to_string())
            .query("oi", "1");
        self.send(req, Some(auth)).await
    }

    /// `POST /orders/regular` (5 s, never retried; timeout after send is `Unknown`).
    pub async fn place_order(&self, auth: &KiteAuth, params: &KiteOrderParams) -> Result<KiteOrderId, KiteError> {
        self.order_limiter().acquire().await;
        let req = KiteRequest::post("/orders/regular").form(params.to_form()).order_write();
        self.send(req, Some(auth)).await
    }

    /// `PUT /orders/{variety}/{order_id}` (5 s, never retried). `variety` is the
    /// order's own variety (orders.md: the URL must carry the right one).
    pub async fn modify_order(
        &self,
        auth: &KiteAuth,
        variety: OrderVariety,
        order_id: &str,
        params: &KiteModifyParams,
    ) -> Result<KiteOrderId, KiteError> {
        check_order_id(order_id)?;
        self.order_limiter().acquire().await;
        let req = KiteRequest::put(format!("/orders/{}/{order_id}", variety.as_str())).form(params.to_form()).order_write();
        self.send(req, Some(auth)).await
    }

    /// `DELETE /orders/{variety}/{order_id}` (5 s, never retried).
    pub async fn cancel_order(
        &self,
        auth: &KiteAuth,
        variety: OrderVariety,
        order_id: &str,
    ) -> Result<KiteOrderId, KiteError> {
        check_order_id(order_id)?;
        self.order_limiter().acquire().await;
        let req = KiteRequest::delete(format!("/orders/{}/{order_id}", variety.as_str())).order_write();
        self.send(req, Some(auth)).await
    }

    /// `GET /orders` (today's orderbook).
    pub async fn orders(&self, auth: &KiteAuth) -> Result<Vec<KiteOrder>, KiteError> {
        let v: Option<Vec<KiteOrder>> = self.send(KiteRequest::get("/orders"), Some(auth)).await?;
        Ok(v.unwrap_or_default())
    }

    /// `GET /orders/{order_id}` (state history of one order, oldest first).
    pub async fn order_history(&self, auth: &KiteAuth, order_id: &str) -> Result<Vec<KiteOrder>, KiteError> {
        check_order_id(order_id)?;
        let v: Option<Vec<KiteOrder>> = self.send(KiteRequest::get(format!("/orders/{order_id}")), Some(auth)).await?;
        Ok(v.unwrap_or_default())
    }

    /// `GET /trades`.
    pub async fn trades(&self, auth: &KiteAuth) -> Result<Vec<KiteTrade>, KiteError> {
        let v: Option<Vec<KiteTrade>> = self.send(KiteRequest::get("/trades"), Some(auth)).await?;
        Ok(v.unwrap_or_default())
    }

    /// `GET /portfolio/positions`.
    pub async fn positions(&self, auth: &KiteAuth) -> Result<KitePositions, KiteError> {
        let v: Option<KitePositions> = self.send(KiteRequest::get("/portfolio/positions"), Some(auth)).await?;
        Ok(v.unwrap_or_default())
    }

    /// `GET /portfolio/holdings`.
    pub async fn holdings(&self, auth: &KiteAuth) -> Result<Vec<KiteHolding>, KiteError> {
        let v: Option<Vec<KiteHolding>> = self.send(KiteRequest::get("/portfolio/holdings"), Some(auth)).await?;
        Ok(v.unwrap_or_default())
    }

    /// `POST /margins/orders` (JSON body). Used once per paper order at placement.
    pub async fn order_margins(
        &self,
        auth: &KiteAuth,
        orders: &[KiteMarginOrderParams],
    ) -> Result<Vec<KiteOrderMargin>, KiteError> {
        let body = serde_json::to_value(orders)
            .map_err(|e| KiteError::NotSent { message: format!("Could not encode the margin request: {e}") })?;
        self.send(KiteRequest::post("/margins/orders").json(body), Some(auth)).await
    }

    /// `POST /margins/basket` (JSON body). With `consider_positions = false`
    /// Kite ignores the user's real positions and open orders, which gives a
    /// standalone margin for paper orders (margins.md, basket margins).
    pub async fn basket_margins(
        &self,
        auth: &KiteAuth,
        orders: &[KiteMarginOrderParams],
        consider_positions: bool,
    ) -> Result<KiteBasketMargin, KiteError> {
        let body = serde_json::to_value(orders)
            .map_err(|e| KiteError::NotSent { message: format!("Could not encode the margin request: {e}") })?;
        let req = KiteRequest::post("/margins/basket")
            .query("consider_positions", if consider_positions { "true" } else { "false" })
            .json(body);
        self.send(req, Some(auth)).await
    }
}

/// Order ids go into the URL path: digits and letters only.
fn check_order_id(order_id: &str) -> Result<(), KiteError> {
    if order_id.is_empty() || !order_id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(KiteError::Rejected {
            error_type: "InputException".into(),
            message: "The order id is not valid.".into(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_form_uses_rupee_strings() {
        let p = KiteOrderParams {
            tradingsymbol: "CRUDEOIL26DECFUT".into(),
            exchange: "MCX".into(),
            transaction_type: "BUY".into(),
            order_type: "LIMIT".into(),
            quantity: 1,
            product: "NRML".into(),
            price: Some(512300),
            trigger_price: None,
            validity: "DAY".into(),
            tag: "AAMT00000001".into(),
            market_protection: None,
        };
        let f = p.to_form();
        assert!(f.contains(&("price", "5123.00".to_string())));
        assert!(!f.iter().any(|(k, _)| *k == "trigger_price" || *k == "market_protection"));
    }

    #[test]
    fn trade_quantity_prefers_quantity_then_filled() {
        let base = serde_json::json!({
            "trade_id": "1", "order_id": "2", "tradingsymbol": "SBIN", "exchange": "NSE",
            "transaction_type": "BUY", "product": "CNC", "average_price": 420.65
        });
        let mut a = base.clone();
        a["quantity"] = 5.into();
        a["filled"] = 3.into();
        let t: KiteTrade = serde_json::from_value(a).unwrap();
        assert_eq!(t.filled_quantity(), 5);
        assert_eq!(t.average_price, 42065);
        let mut b = base.clone();
        b["filled"] = 3.into();
        assert_eq!(serde_json::from_value::<KiteTrade>(b).unwrap().filled_quantity(), 3);
    }

    #[test]
    fn position_multiplier_is_lenient() {
        let p: KitePosition = serde_json::from_value(serde_json::json!({
            "tradingsymbol": "CRUDEOIL26DECFUT", "exchange": "MCX", "product": "NRML",
            "quantity": 1, "multiplier": 100.0, "buy_value": 512300.0, "sell_value": 0
        }))
        .unwrap();
        assert_eq!(p.multiplier, 100);
        assert_eq!(p.buy_value, Some(51_230_000));
    }

    #[test]
    fn basket_margin_reads_initial_and_final() {
        let b: KiteBasketMargin = serde_json::from_value(serde_json::json!({
            "initial": { "type": "", "span": 66832.5, "exposure": 29151.25, "total": 96504.97 },
            "final": { "type": "", "span": 7788.0, "total": 34786.72 },
            "orders": []
        }))
        .unwrap();
        assert_eq!(b.initial.total, 9_650_497);
        assert_eq!(b.final_margin.total, 3_478_672);
    }

    #[test]
    fn modify_form_skips_absent_fields() {
        let m = KiteModifyParams {
            order_type: Some("SL-M".into()),
            quantity: Some(2),
            price: None,
            trigger_price: Some(510000),
            validity: Some("DAY".into()),
            market_protection: Some(-1),
        };
        let f = m.to_form();
        assert!(f.contains(&("trigger_price", "5100.00".to_string())));
        assert!(f.contains(&("market_protection", "-1".to_string())));
        assert!(!f.iter().any(|(k, _)| *k == "price"));
    }

    #[test]
    fn quote_converts_to_view() {
        let q: KiteQuote = serde_json::from_value(serde_json::json!({
            "instrument_token": 147523591u32, "timestamp": "2026-12-10 15:45:56",
            "last_trade_time": "2026-12-10 15:45:52", "last_price": 5123.0, "volume": 1000,
            "ohlc": { "open": 5100.0, "high": 5150.5, "low": 5090.0, "close": 5110.0 },
            "net_change": 0, "oi": 12345.0,
            "depth": { "buy": [{ "price": 5122.0, "quantity": 3, "orders": 2 }], "sell": [] }
        }))
        .unwrap();
        let v = q.to_quote_view("CRUDEOIL18DEC26FUT", "MCX");
        assert_eq!(v.ltp_paise, 512300);
        assert_eq!(v.high_paise, Some(515050));
        assert_eq!(v.oi, Some(12345));
        assert_eq!(v.timestamp_ms, crate::clock::parse_ist_datetime("2026-12-10 15:45:56"));
        assert_eq!(v.depth.unwrap().buy[0].price_paise, 512200);
    }

    #[test]
    fn candles_convert_and_skip_bad_rows() {
        let h: KiteHistorical = serde_json::from_value(serde_json::json!({ "candles": [
            ["2017-12-15T09:15:00+0530", 1704.5, 1705, 1699.25, 1702.8, 2499, 10],
            ["2017-12-15T09:16:00+0530", 1702, 1702, 1698.15, 1698.15, 1271],
            ["garbage", 1, 1, 1, 1, 1]
        ]}))
        .unwrap();
        let c = h.to_candles();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].t, crate::clock::ist_ms(2017, 12, 15, 9, 15, 0));
        assert_eq!(c[0].o_paise, 170450);
        assert_eq!(c[0].oi, Some(10));
        assert_eq!(c[1].oi, None);
        assert_eq!(c[1].v, 1271);
    }

    #[test]
    fn margins_decode_to_paise() {
        let m: KiteMargins = serde_json::from_value(serde_json::json!({
            "equity": { "enabled": true, "net": 99725.05,
              "available": { "live_balance": 99725.05, "opening_balance": 100000, "collateral": 0 },
              "utilised": { "debits": 274.95, "span": 0 } }
        }))
        .unwrap();
        let eq = m.equity.unwrap();
        assert_eq!(eq.net, Some(9_972_505));
        assert_eq!(eq.utilised.debits, Some(27_495));
        assert!(m.commodity.is_none());
    }
}
