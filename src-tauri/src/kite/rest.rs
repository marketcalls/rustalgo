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

use crate::money::{self, Paise};
use crate::types::HistoryInterval;

use super::client::KiteError;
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
    #[serde(default, alias = "quantity")]
    pub filled: i64,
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
    #[serde(default = "one")]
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

/// Form parameters of `PUT /orders/regular/{order_id}`. Absent fields are not sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KiteModifyParams {
    pub order_type: Option<String>,
    pub quantity: Option<i64>,
    pub price: Option<Paise>,
    pub trigger_price: Option<Paise>,
    pub validity: Option<String>,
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

impl KiteClient {
    /// `POST /session/token` (form `api_key`, `request_token`, `checksum`; 15 s;
    /// never retried). No `Authorization` header.
    pub async fn create_session(
        &self,
        api_key: &str,
        request_token: &str,
        checksum: &str,
    ) -> Result<KiteSessionData, KiteError> {
        let _ = (api_key, request_token, checksum);
        Err(KiteError::not_implemented("POST /session/token"))
    }

    /// `DELETE /session/token?api_key=..&access_token=..` (10 s).
    pub async fn delete_session(&self, auth: &KiteAuth) -> Result<(), KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("DELETE /session/token"))
    }

    /// `GET /user/profile` (10 s). Also used to confirm a suspected dead session.
    pub async fn profile(&self, auth: &KiteAuth) -> Result<KiteProfile, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /user/profile"))
    }

    /// `GET /user/margins` (both segments).
    pub async fn margins(&self, auth: &KiteAuth) -> Result<KiteMargins, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /user/margins"))
    }

    /// `GET /instruments` (120 s total, 10 s connect). Returns the raw body; the
    /// caller decompresses gzip (header or `1F 8B` magic) and parses CSV.
    pub async fn instruments_dump(
        &self,
        auth: &KiteAuth,
        on_progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Vec<u8>, KiteError> {
        let _ = (auth, on_progress);
        Err(KiteError::not_implemented("GET /instruments"))
    }

    /// `GET /quote?i=EXCHANGE:TRADINGSYMBOL...` (up to 500 keys, URL-encoded;
    /// shared 1 per second limiter).
    pub async fn quote(&self, auth: &KiteAuth, keys: &[String]) -> Result<HashMap<String, KiteQuote>, KiteError> {
        let _ = (auth, keys);
        Err(KiteError::not_implemented("GET /quote"))
    }

    /// `GET /quote/ltp?i=...` (shared 1 per second limiter).
    pub async fn ltp(&self, auth: &KiteAuth, keys: &[String]) -> Result<HashMap<String, KiteLtp>, KiteError> {
        let _ = (auth, keys);
        Err(KiteError::not_implemented("GET /quote/ltp"))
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
        let _ = (auth, token, interval, from, to);
        Err(KiteError::not_implemented("GET /instruments/historical"))
    }

    /// `POST /orders/regular` (5 s, never retried; timeout after send is `Unknown`).
    pub async fn place_order(&self, auth: &KiteAuth, params: &KiteOrderParams) -> Result<KiteOrderId, KiteError> {
        let _ = (auth, params);
        Err(KiteError::not_implemented("POST /orders/regular"))
    }

    /// `PUT /orders/regular/{order_id}` (5 s, never retried).
    pub async fn modify_order(
        &self,
        auth: &KiteAuth,
        order_id: &str,
        params: &KiteModifyParams,
    ) -> Result<KiteOrderId, KiteError> {
        let _ = (auth, order_id, params);
        Err(KiteError::not_implemented("PUT /orders/regular"))
    }

    /// `DELETE /orders/regular/{order_id}` (5 s, never retried).
    pub async fn cancel_order(&self, auth: &KiteAuth, order_id: &str) -> Result<KiteOrderId, KiteError> {
        let _ = (auth, order_id);
        Err(KiteError::not_implemented("DELETE /orders/regular"))
    }

    /// `GET /orders` (today's orderbook).
    pub async fn orders(&self, auth: &KiteAuth) -> Result<Vec<KiteOrder>, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /orders"))
    }

    /// `GET /orders/{order_id}` (state history of one order, oldest first).
    pub async fn order_history(&self, auth: &KiteAuth, order_id: &str) -> Result<Vec<KiteOrder>, KiteError> {
        let _ = (auth, order_id);
        Err(KiteError::not_implemented("GET /orders/{order_id}"))
    }

    /// `GET /trades`.
    pub async fn trades(&self, auth: &KiteAuth) -> Result<Vec<KiteTrade>, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /trades"))
    }

    /// `GET /portfolio/positions`.
    pub async fn positions(&self, auth: &KiteAuth) -> Result<KitePositions, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /portfolio/positions"))
    }

    /// `GET /portfolio/holdings`.
    pub async fn holdings(&self, auth: &KiteAuth) -> Result<Vec<KiteHolding>, KiteError> {
        let _ = auth;
        Err(KiteError::not_implemented("GET /portfolio/holdings"))
    }

    /// `POST /margins/orders` (JSON body). Used once per paper order at placement.
    pub async fn order_margins(
        &self,
        auth: &KiteAuth,
        orders: &[KiteMarginOrderParams],
    ) -> Result<Vec<KiteOrderMargin>, KiteError> {
        let _ = (auth, orders);
        Err(KiteError::not_implemented("POST /margins/orders"))
    }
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
