//! Paper day rollover and MIS square-off (owner: AGENT STREAM). Spec section 9.
//!
//! Rollover runs on startup and on the first event of a new IST trading day
//! (also a one-shot timer at 06:00 IST): cancel stale DAY orders with "Expired
//! at end of day", move CNC net quantity into `paper_holdings` (T+1
//! simplification), carry NRML positions as overnight, journal
//! `PaperDayRolledOver`. Idempotent.
//!
//! MIS square-off: one-shot timers per exchange (NSE, BSE, NFO, BFO 15:20 IST;
//! MCX 23:20 or 23:45 per `clock::mcx_squareoff_ist`) close open MIS positions
//! with MARKET orders and cancel pending MIS orders. Idempotent.

use chrono::{NaiveDate, NaiveTime};
use rusqlite::Connection;

use crate::error::{AppError, AppResult};

/// Summary of one rollover.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolloverReport {
    pub from_day: String,
    pub to_day: String,
    pub cancelled_orders: u32,
    pub holdings_moved: u32,
    pub positions_carried: u32,
}

/// MIS square-off time (IST) for an exchange on a date.
pub fn squareoff_time(exchange: &str, date: NaiveDate) -> Option<NaiveTime> {
    let _ = (exchange, date);
    todo!("AGENT STREAM: square-off schedule")
}

/// Runs the rollover inside the caller's transaction. A second call for the
/// same `to_day` changes nothing.
pub fn rollover(conn: &Connection, to_day: NaiveDate, now_ms: i64) -> AppResult<RolloverReport> {
    let _ = (conn, to_day, now_ms);
    Err(AppError::not_implemented("paper day rollover"))
}
