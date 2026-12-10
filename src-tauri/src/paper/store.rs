//! Paper persistence (owner: AGENT STREAM). Spec sections 9 and 11.
//!
//! Row types and SQL for `paper_account`, `paper_orders`, `paper_trades`,
//! `paper_positions`, `paper_holdings`, `paper_ledger`, `paper_config`. Every
//! function takes a connection or the caller's transaction; the actor groups
//! them into one transaction per change. Views filter by `account_epoch`.
//! Ids: orders `PAPER-YYYYMMDD-NNNNNN`, trades `PT-YYYYMMDD-NNNNNN`, sequences
//! in `order_counters` (`paper_order_seq`, `paper_trade_seq`).

use rusqlite::Connection;

use crate::error::{AppError, AppResult};
use crate::money::Paise;

/// `paper_account` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub capital_paise: Paise,
    pub used_margin_paise: Paise,
    pub realised_total_paise: Paise,
    pub current_trading_day: String,
    pub account_epoch: i64,
    pub updated_at_ms: i64,
}

/// `paper_orders` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperOrderRow {
    pub order_id: String,
    pub account_epoch: i64,
    pub trading_day: String,
    pub tag: Option<String>,
    pub symbol: String,
    pub exchange: String,
    pub token: u32,
    pub action: String,
    pub quantity: i64,
    pub filled_quantity: i64,
    pub average_price_paise: Option<Paise>,
    pub price_type: String,
    pub product: String,
    pub price_paise: Option<Paise>,
    pub trigger_paise: Option<Paise>,
    pub status: String,
    pub status_message: Option<String>,
    pub margin_blocked_paise: Paise,
    pub eligible_at_ms: i64,
    pub modify_count: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Paper engine settings from `paper_config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaperConfig {
    pub capital_paise: Paise,
    pub slippage_ticks: i64,
    pub latency_ms: i64,
}

pub fn load_account(conn: &Connection) -> AppResult<AccountRow> {
    let _ = conn;
    Err(AppError::not_implemented("paper account read"))
}

pub fn load_config(conn: &Connection) -> AppResult<PaperConfig> {
    let _ = conn;
    Err(AppError::not_implemented("paper config read"))
}

/// Working orders (OPEN, TRIGGER PENDING) of the current epoch.
pub fn load_working_orders(conn: &Connection, epoch: i64) -> AppResult<Vec<PaperOrderRow>> {
    let _ = (conn, epoch);
    Err(AppError::not_implemented("paper working orders read"))
}

/// Next `PAPER-YYYYMMDD-NNNNNN` id (increments the sequence in the caller's transaction).
pub fn next_order_id(conn: &Connection, yyyymmdd: &str) -> AppResult<String> {
    let _ = (conn, yyyymmdd);
    Err(AppError::not_implemented("paper order id"))
}

/// Next `PT-YYYYMMDD-NNNNNN` id.
pub fn next_trade_id(conn: &Connection, yyyymmdd: &str) -> AppResult<String> {
    let _ = (conn, yyyymmdd);
    Err(AppError::not_implemented("paper trade id"))
}
