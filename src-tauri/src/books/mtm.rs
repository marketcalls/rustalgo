//! Positions MTM (owner: AGENT KITE). Spec section 7.
//!
//! Open positions' tokens are subscribed with owner `Positions` in `quote`
//! mode. A `LatestStore` consumer recomputes on tick drains:
//! `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier` and
//! `unrealised = pnl - realised` (LIVE uses Kite fields from the last fetch;
//! PAPER uses the paper multiplier). Results are published as `BooksMtm` with
//! the same event-armed 150 ms throttle as UI ticks.

use std::time::Duration;

use crate::money::Paise;

/// Throttle armed by the first changed tick after a flush.
pub const MTM_THROTTLE: Duration = Duration::from_millis(150);

/// `(sell_value - buy_value) + net_qty * ltp * multiplier`, computed in i128.
/// Returns `None` on overflow.
pub fn position_pnl(
    buy_value_paise: Paise,
    sell_value_paise: Paise,
    net_qty: i64,
    ltp_paise: Paise,
    multiplier: i64,
) -> Option<Paise> {
    let _ = (buy_value_paise, sell_value_paise, net_qty, ltp_paise, multiplier);
    todo!("AGENT KITE: position P&L identity")
}
