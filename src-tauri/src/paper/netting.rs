//! Kite-shaped position netting (owner: AGENT STREAM). Spec section 9.
//!
//! Per (symbol, exchange, product): buy and sell quantity and value in paise;
//! `net_qty = buy_qty - sell_qty`;
//! `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier`;
//! realised on reduce from proportional cost in i128 with half away from zero
//! rounding (`money::mul_div_round`); a reversal resets the cost basis to the
//! fill price; the average price is derived for display.

use crate::money::Paise;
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

    /// Applies one fill.
    pub fn apply_fill(&mut self, action: Action, qty: i64, price_paise: Paise) -> FillEffect {
        let _ = (action, qty, price_paise);
        todo!("AGENT STREAM: netting")
    }

    /// Total P&L at `ltp`.
    pub fn pnl(&self, ltp_paise: Paise) -> Option<Paise> {
        let _ = ltp_paise;
        todo!("AGENT STREAM: pnl identity")
    }
}
