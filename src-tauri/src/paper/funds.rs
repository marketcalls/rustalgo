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

/// Funds identity. Unrealised profit is not added; an unrealised loss reduces
/// what is available.
pub fn available(capital: Paise, realised_total: Paise, used_margin: Paise, unrealised: Paise) -> Paise {
    capital.saturating_add(realised_total).saturating_sub(used_margin).saturating_sub((-unrealised).max(0))
}

/// Margin released when `closed` of `open` units are reduced: rounded down,
/// and the whole remaining block when the position closes, so the total
/// released always equals the total blocked.
pub fn release_pro_rata(blocked: Paise, closed: i64, open: i64) -> Paise {
    if blocked <= 0 || closed <= 0 || open <= 0 {
        return 0;
    }
    if closed >= open {
        return blocked;
    }
    (blocked as i128 * closed as i128 / open as i128) as Paise
}

/// Share of an order's block that moves to the position for `opened` of
/// `quantity` units (rounded down; the rest is released).
pub fn block_share(order_block: Paise, opened: i64, quantity: i64) -> Paise {
    release_pro_rata(order_block, opened, quantity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn funds_identity() {
        // 1 crore capital, 5,000 realised, 2 lakh used, unrealised profit ignored.
        assert_eq!(available(1_000_000_000, 500_000, 20_000_000, 300_000), 980_500_000);
        // An unrealised loss reduces available.
        assert_eq!(available(1_000_000_000, 500_000, 20_000_000, -300_000), 980_200_000);
        assert_eq!(available(1_000_000_000, -500_000, 0, 0), 999_500_000);
    }

    #[test]
    fn pro_rata_release_rounds_down_and_closes_exactly() {
        assert_eq!(release_pro_rata(1_000, 1, 3), 333);
        assert_eq!(release_pro_rata(667, 1, 2), 333);
        assert_eq!(release_pro_rata(334, 1, 1), 334);
        // Total released equals the block.
        assert_eq!(333 + 333 + 334, 1_000);
        assert_eq!(release_pro_rata(1_000, 5, 3), 1_000);
        assert_eq!(release_pro_rata(0, 1, 3), 0);
        assert_eq!(block_share(900, 2, 3), 600);
    }
}
