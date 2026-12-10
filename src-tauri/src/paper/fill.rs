//! Tick-driven fill rules (owner: AGENT STREAM). Spec section 9.
//!
//! - MARKET: best ask (BUY) or best bid (SELL) from depth when present and
//!   fresh, else the fresh LTP, plus `slippage_ticks` adverse ticks.
//! - LIMIT BUY fills when best ask (or LTP) is at or below the limit, at the
//!   better of the limit and that price; SELL mirrored.
//! - SL and SL-M trigger when LTP crosses the trigger (using the window min and
//!   max since the last drain); SL then behaves as LIMIT at its price, SL-M as MARKET.
//! - Eligible only `latency_ms` after acceptance, evaluated on the next tick.
//! - Never fill on a stale price (older than 10 s).

use crate::money::Paise;
use crate::types::{Action, PriceType};

/// Market view for one token at a drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FillQuote {
    pub ltp_paise: Paise,
    pub best_bid_paise: Option<Paise>,
    pub best_ask_paise: Option<Paise>,
    /// Min and max LTP since the previous drain.
    pub window: Option<(Paise, Paise)>,
    /// When the LTP was last updated.
    pub ltp_at_ms: i64,
}

/// The parts of a working order the fill rules need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkingOrder {
    pub action: Action,
    pub price_type: PriceType,
    pub price_paise: Option<Paise>,
    pub trigger_paise: Option<Paise>,
    /// True once an SL or SL-M order has triggered.
    pub triggered: bool,
    pub eligible_at_ms: i64,
    pub tick_paise: Paise,
}

/// What to do with an order on this drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillDecision {
    /// Nothing happens.
    Wait,
    /// SL or SL-M trigger crossed; the order is now working as LIMIT or MARKET.
    Trigger,
    /// Fill the whole quantity at this price.
    Fill { price_paise: Paise },
}

/// Evaluates one working order against one quote.
pub fn evaluate(order: &WorkingOrder, quote: &FillQuote, now_ms: i64, slippage_ticks: i64) -> FillDecision {
    let _ = (order, quote, now_ms, slippage_ticks);
    todo!("AGENT STREAM: fill rules")
}
