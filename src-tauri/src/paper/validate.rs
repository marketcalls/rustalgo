//! Paper order validation (owner: AGENT STREAM). Spec section 9.
//!
//! Section 8 rules (`orders::validate_order`) plus: market open for the
//! exchange (NSE, BSE, NFO, BFO 09:15 to 15:30 IST; MCX 09:00 to 23:30, or
//! 23:55 when the US is on standard time, see `clock::mcx_close_ist`); weekends
//! closed; at most 25 modifications; sufficient funds. Rejections are stored
//! as REJECTED orders with a readable reason.

use chrono::{DateTime, NaiveTime};
use chrono_tz::Tz;

use crate::clock::{is_weekend, mcx_close_ist, IST};
use crate::money::{self, Paise};
use crate::types::{Action, PriceType};

/// Maximum modifications per paper order.
pub const MAX_MODIFICATIONS: i64 = 25;

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).expect("valid time")
}

/// Market hours (IST) for an exchange on the given date, or `None` when closed
/// (weekends, index exchanges, exchanges not traded in Phase 1).
pub fn market_hours(exchange: &str, date: chrono::NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
    if is_weekend(date) {
        return None;
    }
    match exchange {
        "NSE" | "BSE" | "NFO" | "BFO" => Some((hm(9, 15), hm(15, 30))),
        "MCX" => Some((hm(9, 0), mcx_close_ist(date))),
        _ => None,
    }
}

/// True when the exchange is open at this IST instant (open inclusive, close exclusive).
pub fn is_market_open(exchange: &str, at: DateTime<Tz>) -> bool {
    let at = at.with_timezone(&IST);
    let t = at.time();
    market_hours(exchange, at.date_naive()).is_some_and(|(open, close)| t >= open && t < close)
}

/// The sentence shown when an order is refused because the market is closed.
pub fn closed_reason(exchange: &str, at: DateTime<Tz>) -> String {
    let at = at.with_timezone(&IST);
    match market_hours(exchange, at.date_naive()) {
        Some((open, close)) => format!(
            "The {exchange} market is closed now. Paper orders on {exchange} are accepted from {} to {} IST.",
            open.format("%H:%M"),
            close.format("%H:%M")
        ),
        None if is_weekend(at.date_naive()) => {
            format!("The {exchange} market is closed on weekends. Paper orders are accepted on weekdays only.")
        }
        None => format!("Paper orders are not accepted for {exchange}."),
    }
}

/// Kite refuses a stop-loss whose trigger is already crossed by the last
/// price; the paper engine does the same when it has a fresh LTP.
pub fn trigger_side_problem(action: Action, price_type: PriceType, trigger: Option<Paise>, ltp: Option<Paise>) -> Option<String> {
    if !price_type.needs_trigger() {
        return None;
    }
    let (t, l) = (trigger?, ltp?);
    match action {
        Action::Buy if t <= l => Some(format!(
            "The trigger price {} for a BUY stop-loss order must be above the last traded price {}.",
            money::paise_to_rupee_string(t),
            money::paise_to_rupee_string(l)
        )),
        Action::Sell if t >= l => Some(format!(
            "The trigger price {} for a SELL stop-loss order must be below the last traded price {}.",
            money::paise_to_rupee_string(t),
            money::paise_to_rupee_string(l)
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ist_from_ms;
    use crate::clock::ist_ms;

    fn at(y: i32, m: u32, d: u32, hh: u32, mm: u32) -> DateTime<Tz> {
        ist_from_ms(ist_ms(y, m, d, hh, mm, 0))
    }

    #[test]
    fn equity_and_fo_hours() {
        // Thursday 10 Dec 2026.
        assert!(!is_market_open("NFO", at(2026, 12, 10, 9, 14)));
        assert!(is_market_open("NFO", at(2026, 12, 10, 9, 15)));
        assert!(is_market_open("NSE", at(2026, 12, 10, 15, 29)));
        assert!(!is_market_open("BSE", at(2026, 12, 10, 15, 30)));
        assert!(!is_market_open("NSE_INDEX", at(2026, 12, 10, 11, 0)));
        assert!(!is_market_open("CDS", at(2026, 12, 10, 11, 0)));
        // Saturday.
        assert!(!is_market_open("NSE", at(2026, 12, 12, 11, 0)));
        assert!(closed_reason("NSE", at(2026, 12, 12, 11, 0)).contains("weekends"));
        assert!(closed_reason("NFO", at(2026, 12, 10, 16, 0)).contains("09:15 to 15:30"));
    }

    #[test]
    fn mcx_close_follows_the_us_dst_rule() {
        // Winter (US standard time): open until 23:55.
        assert!(is_market_open("MCX", at(2026, 12, 10, 9, 0)));
        assert!(!is_market_open("MCX", at(2026, 12, 10, 8, 59)));
        assert!(is_market_open("MCX", at(2026, 12, 10, 23, 40)));
        assert!(is_market_open("MCX", at(2026, 12, 10, 23, 54)));
        assert!(!is_market_open("MCX", at(2026, 12, 10, 23, 55)));
        // Summer (US daylight time): closes at 23:30.
        assert!(is_market_open("MCX", at(2026, 7, 1, 23, 29)));
        assert!(!is_market_open("MCX", at(2026, 7, 1, 23, 30)));
        assert!(!is_market_open("MCX", at(2026, 7, 1, 23, 40)));
        // Boundary days of 2026: DST from Sun 8 Mar to Sun 1 Nov.
        assert!(is_market_open("MCX", at(2026, 3, 6, 23, 40))); // Friday before DST: winter hours
        assert!(!is_market_open("MCX", at(2026, 3, 9, 23, 40))); // Monday after DST starts
        assert!(!is_market_open("MCX", at(2026, 10, 30, 23, 40))); // Friday before DST ends
        assert!(is_market_open("MCX", at(2026, 11, 2, 23, 40))); // Monday after DST ends
        assert_eq!(market_hours("MCX", chrono::NaiveDate::from_ymd_opt(2026, 7, 1).unwrap()).unwrap().1, hm(23, 30));
        assert!(closed_reason("MCX", at(2026, 12, 10, 23, 56)).contains("09:00 to 23:55"));
    }

    #[test]
    fn stop_loss_trigger_side() {
        assert!(trigger_side_problem(Action::Buy, PriceType::Sl, Some(100), Some(100)).is_some());
        assert!(trigger_side_problem(Action::Buy, PriceType::SlM, Some(101), Some(100)).is_none());
        assert!(trigger_side_problem(Action::Sell, PriceType::Sl, Some(99), Some(100)).is_none());
        assert!(trigger_side_problem(Action::Sell, PriceType::SlM, Some(100), Some(100)).is_some());
        assert!(trigger_side_problem(Action::Buy, PriceType::Limit, Some(1), Some(100)).is_none());
        assert!(trigger_side_problem(Action::Buy, PriceType::Sl, Some(1), None).is_none());
    }
}
