//! Paper order validation (owner: AGENT STREAM). Spec section 9.
//!
//! Section 8 rules (`orders::validate_order`) plus: market open for the
//! exchange (NSE, BSE, NFO, BFO 09:15 to 15:30 IST; MCX 09:00 to 23:30, or
//! 23:55 when the US is on standard time, see `clock::mcx_close_ist`); weekends
//! closed; at most 25 modifications; sufficient funds. Rejections are stored
//! as REJECTED orders with a readable reason.

use chrono::{DateTime, NaiveTime};
use chrono_tz::Tz;

/// Maximum modifications per paper order.
pub const MAX_MODIFICATIONS: i64 = 25;

/// Market hours (IST) for an exchange on the given date, or `None` when closed
/// (weekends, index exchanges).
pub fn market_hours(exchange: &str, date: chrono::NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
    let _ = (exchange, date);
    todo!("AGENT STREAM: market_timing table")
}

/// True when the exchange is open at this IST instant.
pub fn is_market_open(exchange: &str, at: DateTime<Tz>) -> bool {
    let _ = (exchange, at);
    todo!("AGENT STREAM: market open check")
}
