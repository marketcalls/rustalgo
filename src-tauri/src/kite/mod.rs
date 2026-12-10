//! Kite Connect v3 boundary.
//!
//! - `client`: HTTP client, the one place that builds the `Authorization`
//!   header, rate limiters and the response classifier.
//! - `auth`: login URL, state digest, redirect validation, checksum.
//! - `session`: `SessionHandle` (SessionActor).
//! - `login_window`: the `kite-login` webview window.
//! - `instruments`: master contract download, parse, transform, import (`InstrumentService`).
//! - `rest`: typed REST endpoints (funds, books, quotes, history, margins, orders).
//! - `ticker`: WebSocket supervisor.
//! - `parser`: binary and text frame parser.
//!
//! This file holds the small types shared by several Kite submodules and by
//! other modules (`KiteAuth`, `OrderFrame`).

pub mod auth;
pub mod client;
pub mod instruments;
pub mod login_window;
pub mod parser;
pub mod rest;
pub mod session;
pub mod ticker;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::money::{self, Paise};

pub use client::{KiteClient, KiteError};

/// Credentials for authenticated Kite calls. Internal only: never serialised,
/// never sent over IPC, never logged (`Debug` is redacted).
#[derive(Clone)]
pub struct KiteAuth {
    pub api_key: String,
    pub access_token: Zeroizing<String>,
    /// Session generation this token belongs to. Results computed with an older
    /// generation are discarded.
    pub generation: u64,
}

impl std::fmt::Debug for KiteAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiteAuth")
            .field("api_key", &crate::db::settings::mask_api_key(&self.api_key))
            .field("access_token", &"<redacted>")
            .field("generation", &self.generation)
            .finish()
    }
}

/// One WebSocket `order` text frame (`{"type":"order","data":{...}}`), the `data`
/// object parsed into paise. Same fields as the Kite postback payload
/// (postbacks.md). `raw` keeps the original JSON for the `order_frames` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderFrame {
    pub order_id: String,
    #[serde(default)]
    pub exchange_order_id: Option<String>,
    #[serde(default)]
    pub parent_order_id: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub status_message: Option<String>,
    #[serde(default)]
    pub tradingsymbol: String,
    #[serde(default)]
    pub exchange: String,
    #[serde(default)]
    pub instrument_token: Option<u32>,
    #[serde(default)]
    pub transaction_type: String,
    #[serde(default)]
    pub order_type: String,
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub variety: Option<String>,
    #[serde(default)]
    pub validity: Option<String>,
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub filled_quantity: i64,
    #[serde(default)]
    pub pending_quantity: i64,
    #[serde(default)]
    pub cancelled_quantity: i64,
    #[serde(rename = "price", default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub price_paise: Option<Paise>,
    #[serde(rename = "trigger_price", default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub trigger_price_paise: Option<Paise>,
    #[serde(rename = "average_price", default, deserialize_with = "money::serde_rupees_opt::deserialize")]
    pub average_price_paise: Option<Paise>,
    #[serde(default)]
    pub tag: Option<String>,
    /// Kite `order_timestamp` ("YYYY-MM-DD HH:MM:SS", IST).
    #[serde(default)]
    pub order_timestamp: Option<String>,
    #[serde(default)]
    pub exchange_timestamp: Option<String>,
    /// Set by the parser (UTC epoch ms).
    #[serde(skip)]
    pub received_at_ms: i64,
    /// Original `data` object.
    #[serde(skip)]
    pub raw: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_frame_reads_postback_shape() {
        let json = serde_json::json!({
            "order_id": "220303000308932", "status": "COMPLETE", "tradingsymbol": "SBIN",
            "exchange": "NSE", "instrument_token": 779521, "transaction_type": "BUY",
            "order_type": "MARKET", "product": "CNC", "quantity": 1, "price": 0,
            "trigger_price": 0, "average_price": 470.05, "filled_quantity": 1,
            "pending_quantity": 0, "cancelled_quantity": 0, "tag": null, "meta": {}
        });
        let f: OrderFrame = serde_json::from_value(json).unwrap();
        assert_eq!(f.average_price_paise, Some(47005));
        assert_eq!(f.price_paise, Some(0));
        assert_eq!(f.tag, None);
    }

    #[test]
    fn auth_debug_is_redacted() {
        let a = KiteAuth { api_key: "abcdefghij".into(), access_token: Zeroizing::new("SECRET".into()), generation: 3 };
        let s = format!("{a:?}");
        assert!(!s.contains("SECRET"));
        assert!(!s.contains("ghij"));
    }
}
