//! Paper funds (owner: AGENT STREAM). Spec section 9.
//!
//! `available = capital + realised_total - used_margin - max(0, -unrealised)`.
//! Charges are not computed in Phase 1. Margin: one `POST /margins/orders` at
//! placement, block `total`; an order that only reduces a position blocks
//! nothing; CNC BUY blocks price times quantity; release pro rata on reduce,
//! fully on close, and an unfilled order's block on cancel or reject.

use crate::money::Paise;

/// Text shown in the charges column.
pub const CHARGES_NOTE: &str = "not calculated in Phase 1";

/// Funds identity.
pub fn available(capital: Paise, realised_total: Paise, used_margin: Paise, unrealised: Paise) -> Paise {
    let _ = (capital, realised_total, used_margin, unrealised);
    todo!("AGENT STREAM: funds identity")
}
