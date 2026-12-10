//! Kite-shaped position netting (owner: AGENT STREAM). Spec section 9.
//!
//! Per (symbol, exchange, product): buy and sell quantity and value in paise;
//! `net_qty = buy_qty - sell_qty`;
//! `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier`;
//! realised on reduce from proportional cost in i128 with half away from zero
//! rounding (`money::mul_div_round`); a reversal resets the cost basis to the
//! fill price; the average price is derived for display.
//!
//! The open cost (signed, multiplier included) is derived, never stored:
//! `open_cost = buy_value - sell_value + realised`. For a long position it is
//! `net_qty * average * multiplier`; for a short one it is negative. Closing
//! `q` of `n` open units realises `sign(n) * q * price * multiplier - open_cost * q / |n|`.
//! Because the cost basis is derived, a reversal automatically leaves the new
//! open quantity at the fill price, and a full close realises the exact cost.

use crate::money::{self, Paise};
use crate::types::Action;

/// Netting state of one paper position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PositionState {
    pub buy_qty: i64,
    pub sell_qty: i64,
    /// Sum of `qty * price * multiplier` for buys.
    pub buy_value_paise: Paise,
    pub sell_value_paise: Paise,
    pub realised_paise: Paise,
    pub multiplier: i64,
}

/// Effect of one fill on a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FillEffect {
    pub realised_delta_paise: Paise,
    /// Quantity that reduced the previous net position.
    pub closed_qty: i64,
    /// True when the fill flipped the sign of the net position.
    pub reversed: bool,
}

impl PositionState {
    pub fn net_qty(&self) -> i64 {
        self.buy_qty - self.sell_qty
    }

    fn mult(&self) -> i64 {
        self.multiplier.max(1)
    }

    /// Signed cost of the open quantity (multiplier included).
    pub fn open_cost(&self) -> Paise {
        self.buy_value_paise - self.sell_value_paise + self.realised_paise
    }

    /// Average price of the open quantity, rounded half away from zero (display only).
    pub fn average_open_price(&self) -> Option<Paise> {
        let net = self.net_qty();
        if net == 0 {
            return None;
        }
        money::mul_div_round(self.open_cost(), 1, net.checked_mul(self.mult())?)
    }

    /// Applies one fill.
    pub fn apply_fill(&mut self, action: Action, qty: i64, price_paise: Paise) -> FillEffect {
        if qty <= 0 {
            return FillEffect::default();
        }
        let m = self.mult();
        let prev_net = self.net_qty();
        let cost = self.open_cost();
        let reduces = (prev_net > 0 && action == Action::Sell) || (prev_net < 0 && action == Action::Buy);
        let closed = if reduces { qty.min(prev_net.abs()) } else { 0 };
        let value = (qty as i128 * price_paise as i128 * m as i128) as Paise;
        let mut realised = 0;
        if closed > 0 {
            let portion = money::mul_div_round(cost, closed, prev_net.abs()).unwrap_or(cost);
            let closed_value = (closed as i128 * price_paise as i128 * m as i128) as Paise;
            realised = prev_net.signum() * closed_value - portion;
        }
        match action {
            Action::Buy => {
                self.buy_qty += qty;
                self.buy_value_paise += value;
            }
            Action::Sell => {
                self.sell_qty += qty;
                self.sell_value_paise += value;
            }
        }
        self.realised_paise += realised;
        FillEffect { realised_delta_paise: realised, closed_qty: closed, reversed: closed > 0 && qty > closed }
    }

    /// Total P&L at `ltp` (`None` on overflow).
    pub fn pnl(&self, ltp_paise: Paise) -> Option<Paise> {
        let v = (self.sell_value_paise as i128 - self.buy_value_paise as i128)
            + self.net_qty() as i128 * ltp_paise as i128 * self.mult() as i128;
        i64::try_from(v).ok()
    }

    /// Unrealised P&L at `ltp`: `pnl - realised`.
    pub fn unrealised(&self, ltp_paise: Paise) -> Option<Paise> {
        self.pnl(ltp_paise)?.checked_sub(self.realised_paise)
    }

    /// The same open position restated as a fresh day: only the open quantity
    /// at its cost, realised zero (used by the day rollover for carried positions).
    pub fn carried(&self) -> PositionState {
        let net = self.net_qty();
        let cost = self.open_cost();
        let mut s = PositionState { multiplier: self.multiplier, ..PositionState::default() };
        if net > 0 {
            s.buy_qty = net;
            s.buy_value_paise = cost;
        } else if net < 0 {
            s.sell_qty = -net;
            s.sell_value_paise = -cost;
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(m: i64) -> PositionState {
        PositionState { multiplier: m, ..PositionState::default() }
    }

    #[test]
    fn open_add_and_partial_reduce() {
        let mut p = pos(1);
        p.apply_fill(Action::Buy, 50, 10_000);
        p.apply_fill(Action::Buy, 25, 10_300);
        assert_eq!(p.net_qty(), 75);
        assert_eq!(p.open_cost(), 757_500);
        assert_eq!(p.average_open_price(), Some(10_100));
        // Sell 30 at 102.00: cost portion 757,500 * 30 / 75 = 303,000.
        let e = p.apply_fill(Action::Sell, 30, 10_200);
        assert_eq!(e, FillEffect { realised_delta_paise: 306_000 - 303_000, closed_qty: 30, reversed: false });
        assert_eq!(p.net_qty(), 45);
        assert_eq!(p.average_open_price(), Some(10_100));
        // Identity: pnl = realised + unrealised.
        let ltp = 10_150;
        assert_eq!(p.pnl(ltp).unwrap(), p.realised_paise + p.unrealised(ltp).unwrap());
        assert_eq!(p.unrealised(ltp), Some(45 * 50));
        // Close the rest at 99.00: exact cost released, no residue.
        let e = p.apply_fill(Action::Sell, 45, 9_900);
        assert_eq!(e.realised_delta_paise, 45 * 9_900 - 454_500);
        assert_eq!(p.net_qty(), 0);
        assert_eq!(p.open_cost(), 0);
        assert_eq!(p.pnl(1).unwrap(), p.realised_paise);
        assert_eq!(p.realised_paise, 3_000 - 9_000);
    }

    #[test]
    fn rounding_is_half_away_from_zero_and_exact_on_close() {
        let mut p = pos(1);
        p.apply_fill(Action::Buy, 1, 100);
        p.apply_fill(Action::Buy, 1, 101);
        p.apply_fill(Action::Buy, 1, 101);
        // Cost 302 over 3: closing 1 takes 100.67, rounded to 101.
        let e = p.apply_fill(Action::Sell, 1, 200);
        assert_eq!(e.realised_delta_paise, 200 - 101);
        let e = p.apply_fill(Action::Sell, 2, 200);
        assert_eq!(e.realised_delta_paise, 400 - 201);
        assert_eq!(p.realised_paise, 3 * 200 - 302);
    }

    #[test]
    fn short_positions_and_reversal_reset_the_cost_basis() {
        let mut p = pos(100); // CRUDEOIL multiplier
        let e = p.apply_fill(Action::Sell, 2, 512_300);
        assert_eq!(e.closed_qty, 0);
        assert_eq!(p.net_qty(), -2);
        assert_eq!(p.open_cost(), -2 * 512_300 * 100);
        assert_eq!(p.average_open_price(), Some(512_300));
        // Buy 5 at 510,000: closes 2 (profit 2 * 2,300 * 100) and opens 3 long at 510,000.
        let e = p.apply_fill(Action::Buy, 5, 510_000);
        assert_eq!(e, FillEffect { realised_delta_paise: 2 * 2_300 * 100, closed_qty: 2, reversed: true });
        assert_eq!(p.net_qty(), 3);
        assert_eq!(p.average_open_price(), Some(510_000));
        assert_eq!(p.unrealised(511_000), Some(3 * 1_000 * 100));
        assert_eq!(p.pnl(511_000), Some(460_000 + 300_000));
    }

    #[test]
    fn carried_keeps_the_open_cost() {
        let mut p = pos(1);
        p.apply_fill(Action::Buy, 10, 1_000);
        p.apply_fill(Action::Sell, 4, 1_100);
        let c = p.carried();
        assert_eq!(c.net_qty(), 6);
        assert_eq!(c.realised_paise, 0);
        assert_eq!(c.open_cost(), p.open_cost());
        assert_eq!(c.unrealised(1_050), p.unrealised(1_050));
        let mut s = pos(1);
        s.apply_fill(Action::Sell, 3, 500);
        assert_eq!(s.carried(), PositionState { sell_qty: 3, sell_value_paise: 1_500, multiplier: 1, ..PositionState::default() });
    }
}
