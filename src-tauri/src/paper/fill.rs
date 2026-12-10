//! Tick-driven fill rules (owner: AGENT STREAM). Spec section 9.
//!
//! - MARKET: best ask (BUY) or best bid (SELL) from depth when present and
//!   fresh, else the fresh LTP, plus `slippage_ticks` adverse ticks.
//! - LIMIT BUY fills when best ask (or LTP) is at or below the limit, at the
//!   better of the limit and that price; SELL mirrored.
//! - SL and SL-M trigger when LTP crosses the trigger (using the window min and
//!   max since the last drain); SL then behaves as LIMIT at its price, SL-M as
//!   MARKET. On the drain that triggers an SL, the limit is checked against the
//!   current price only (a price seen before the trigger cannot fill it), so a
//!   gap past the limit leaves the order OPEN.
//! - Eligible only `latency_ms` after acceptance, evaluated on the next tick.
//! - Never fill on a stale price (older than 10 s).

use crate::market::latest::STALE_AFTER_MS;
use crate::money::Paise;
use crate::types::{Action, PriceType};

/// Market view for one token at a drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FillQuote {
    pub ltp_paise: Paise,
    /// Only set when depth is present and fresh.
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
    /// Fill the whole quantity at this price (an untriggered stop order is
    /// triggered by the same decision).
    Fill { price_paise: Paise },
}

/// MARKET price: the touch on the other side (or LTP), plus adverse slippage.
/// A SELL never fills below one tick.
pub fn market_price(action: Action, quote: &FillQuote, tick: Paise, slippage_ticks: i64) -> Paise {
    let tick = tick.max(1);
    let slip = slippage_ticks.max(0).saturating_mul(tick);
    match action {
        Action::Buy => quote.best_ask_paise.unwrap_or(quote.ltp_paise).saturating_add(slip),
        Action::Sell => quote.best_bid_paise.unwrap_or(quote.ltp_paise).saturating_sub(slip).max(tick),
    }
}

/// LIMIT price, or `None` when the limit is not marketable now.
pub fn limit_price(action: Action, limit: Paise, quote: &FillQuote) -> Option<Paise> {
    match action {
        Action::Buy => {
            let reference = quote.best_ask_paise.unwrap_or(quote.ltp_paise);
            (reference <= limit).then_some(reference.min(limit))
        }
        Action::Sell => {
            let reference = quote.best_bid_paise.unwrap_or(quote.ltp_paise);
            (reference >= limit).then_some(reference.max(limit))
        }
    }
}

/// Evaluates one working order against one quote.
pub fn evaluate(order: &WorkingOrder, quote: &FillQuote, now_ms: i64, slippage_ticks: i64) -> FillDecision {
    if now_ms < order.eligible_at_ms {
        return FillDecision::Wait;
    }
    let ltp = quote.ltp_paise;
    if ltp <= 0 || now_ms - quote.ltp_at_ms > STALE_AFTER_MS {
        return FillDecision::Wait;
    }
    let mut just_triggered = false;
    if order.price_type.needs_trigger() && !order.triggered {
        let Some(trigger) = order.trigger_paise else { return FillDecision::Wait };
        let (lo, hi) = quote.window.map(|(lo, hi)| (lo.min(ltp), hi.max(ltp))).unwrap_or((ltp, ltp));
        let crossed = match order.action {
            Action::Buy => hi >= trigger,
            Action::Sell => lo <= trigger,
        };
        if !crossed {
            return FillDecision::Wait;
        }
        just_triggered = true;
    }
    let price = match order.price_type {
        PriceType::Market | PriceType::SlM => Some(market_price(order.action, quote, order.tick_paise, slippage_ticks)),
        PriceType::Limit | PriceType::Sl => order.price_paise.and_then(|limit| limit_price(order.action, limit, quote)),
    };
    match price {
        Some(p) => FillDecision::Fill { price_paise: p },
        None if just_triggered => FillDecision::Trigger,
        None => FillDecision::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn order(action: Action, pt: PriceType, price: Option<Paise>, trigger: Option<Paise>) -> WorkingOrder {
        WorkingOrder {
            action,
            price_type: pt,
            price_paise: price,
            trigger_paise: trigger,
            triggered: false,
            eligible_at_ms: NOW - 1,
            tick_paise: 5,
        }
    }

    fn quote(ltp: Paise, bid: Option<Paise>, ask: Option<Paise>) -> FillQuote {
        FillQuote { ltp_paise: ltp, best_bid_paise: bid, best_ask_paise: ask, window: None, ltp_at_ms: NOW - 100 }
    }

    #[test]
    fn market_buy_fills_at_best_ask_and_sell_at_best_bid() {
        let q = quote(10_000, Some(9_995), Some(10_010));
        assert_eq!(evaluate(&order(Action::Buy, PriceType::Market, None, None), &q, NOW, 0), FillDecision::Fill { price_paise: 10_010 });
        assert_eq!(evaluate(&order(Action::Sell, PriceType::Market, None, None), &q, NOW, 0), FillDecision::Fill { price_paise: 9_995 });
        // Slippage: two adverse ticks of 5 paise.
        assert_eq!(evaluate(&order(Action::Buy, PriceType::Market, None, None), &q, NOW, 2), FillDecision::Fill { price_paise: 10_020 });
        assert_eq!(evaluate(&order(Action::Sell, PriceType::Market, None, None), &q, NOW, 2), FillDecision::Fill { price_paise: 9_985 });
        // Without depth: the LTP.
        let q = quote(10_000, None, None);
        assert_eq!(evaluate(&order(Action::Buy, PriceType::Market, None, None), &q, NOW, 0), FillDecision::Fill { price_paise: 10_000 });
        // A SELL never goes below one tick.
        assert_eq!(market_price(Action::Sell, &quote(5, None, None), 5, 3), 5);
    }

    #[test]
    fn limit_rests_then_fills_at_the_better_price() {
        let buy = order(Action::Buy, PriceType::Limit, Some(10_000), None);
        assert_eq!(evaluate(&buy, &quote(10_050, Some(10_040), Some(10_060)), NOW, 0), FillDecision::Wait);
        assert_eq!(evaluate(&buy, &quote(10_000, Some(9_990), Some(10_000)), NOW, 0), FillDecision::Fill { price_paise: 10_000 });
        // Ask below the limit: fill at the ask (better for the buyer).
        assert_eq!(evaluate(&buy, &quote(9_990, Some(9_980), Some(9_985)), NOW, 0), FillDecision::Fill { price_paise: 9_985 });
        // No depth: LTP decides.
        assert_eq!(evaluate(&buy, &quote(9_995, None, None), NOW, 0), FillDecision::Fill { price_paise: 9_995 });
        let sell = order(Action::Sell, PriceType::Limit, Some(10_000), None);
        assert_eq!(evaluate(&sell, &quote(9_990, Some(9_985), Some(9_995)), NOW, 0), FillDecision::Wait);
        assert_eq!(evaluate(&sell, &quote(10_020, Some(10_015), Some(10_025)), NOW, 0), FillDecision::Fill { price_paise: 10_015 });
    }

    #[test]
    fn sl_triggers_on_the_window_min_and_max() {
        // SELL SL trigger 100.00, limit 99.00. The price dipped to 99.50 and came
        // back to 101.00 between drains: the trigger is not lost.
        let mut q = quote(10_100, Some(10_095), Some(10_105));
        let sl = order(Action::Sell, PriceType::Sl, Some(9_900), Some(10_000));
        assert_eq!(evaluate(&sl, &q, NOW, 0), FillDecision::Wait);
        q.window = Some((9_950, 10_150));
        assert_eq!(evaluate(&sl, &q, NOW, 0), FillDecision::Fill { price_paise: 10_095 });
        // BUY SL-M trigger 102.00: the window max reached it.
        let slm = order(Action::Buy, PriceType::SlM, None, Some(10_200));
        q.window = Some((10_000, 10_210));
        assert_eq!(evaluate(&slm, &q, NOW, 0), FillDecision::Fill { price_paise: 10_105 });
        q.window = Some((10_000, 10_150));
        assert_eq!(evaluate(&slm, &q, NOW, 0), FillDecision::Wait);
    }

    #[test]
    fn sl_gap_past_the_limit_stays_open() {
        // BUY SL trigger 100.00, limit 101.00. The price gaps from 99.00 to 105.00.
        let sl = order(Action::Buy, PriceType::Sl, Some(10_100), Some(10_000));
        let mut q = quote(10_500, Some(10_495), Some(10_505));
        q.window = Some((9_900, 10_500));
        assert_eq!(evaluate(&sl, &q, NOW, 0), FillDecision::Trigger);
        // Now triggered: it rests as a LIMIT at 101.00.
        let triggered = WorkingOrder { triggered: true, ..sl };
        q.window = Some((10_400, 10_500));
        assert_eq!(evaluate(&triggered, &q, NOW, 0), FillDecision::Wait);
        // Price comes back to 100.80: fills at the ask.
        assert_eq!(evaluate(&triggered, &quote(10_080, Some(10_075), Some(10_085)), NOW, 0), FillDecision::Fill { price_paise: 10_085 });
    }

    #[test]
    fn stale_price_never_fills() {
        let buy = order(Action::Buy, PriceType::Market, None, None);
        let mut q = quote(10_000, Some(9_995), Some(10_005));
        q.ltp_at_ms = NOW - STALE_AFTER_MS - 1;
        assert_eq!(evaluate(&buy, &q, NOW, 0), FillDecision::Wait);
        q.ltp_at_ms = NOW - STALE_AFTER_MS;
        assert_eq!(evaluate(&buy, &q, NOW, 0), FillDecision::Fill { price_paise: 10_005 });
        // A stale price does not trigger a stop either.
        let mut q = quote(9_000, None, None);
        q.ltp_at_ms = 0;
        assert_eq!(evaluate(&order(Action::Sell, PriceType::SlM, None, Some(10_000)), &q, NOW, 0), FillDecision::Wait);
        // No price at all.
        assert_eq!(evaluate(&buy, &quote(0, None, None), NOW, 0), FillDecision::Wait);
    }

    #[test]
    fn latency_eligibility() {
        let mut buy = order(Action::Buy, PriceType::Market, None, None);
        buy.eligible_at_ms = NOW + 250;
        let q = quote(10_000, None, Some(10_005));
        assert_eq!(evaluate(&buy, &q, NOW, 0), FillDecision::Wait);
        assert_eq!(evaluate(&buy, &q, NOW + 249, 0), FillDecision::Wait);
        assert_eq!(evaluate(&buy, &q, NOW + 250, 0), FillDecision::Fill { price_paise: 10_005 });
    }
}
