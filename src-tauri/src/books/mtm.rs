//! Positions MTM (owner: AGENT KITE). Spec section 7.
//!
//! Open positions' tokens are subscribed with owner `Positions` in `quote`
//! mode. A `LatestStore` consumer recomputes on tick drains:
//! `pnl = (sell_value - buy_value) + net_qty * ltp * multiplier` and
//! `unrealised = pnl - realised` (LIVE uses Kite fields from the last fetch;
//! PAPER uses the paper multiplier). Results are published as `BooksMtm` with
//! the same event-armed 150 ms throttle as UI ticks.

use std::collections::HashMap;
use std::time::Duration;

use crate::money::Paise;
use crate::types::{MtmRow, PositionRow};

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
    let v = (sell_value_paise as i128 - buy_value_paise as i128)
        + net_qty as i128 * ltp_paise as i128 * multiplier as i128;
    i64::try_from(v).ok()
}

/// MTM rows for the positions whose token has a new LTP in `ltps`
/// (token to LTP in paise). Rows without a token, or whose P&L overflows, are
/// left out. `unrealised = pnl - realised` (realised 0 when unknown).
pub fn mtm_rows(positions: &[PositionRow], ltps: &HashMap<u32, Paise>) -> Vec<MtmRow> {
    positions
        .iter()
        .filter_map(|p| {
            let ltp = *ltps.get(&p.token?)?;
            if ltp <= 0 {
                return None;
            }
            let pnl = position_pnl(p.buy_value_paise, p.sell_value_paise, p.net_qty, ltp, p.multiplier.max(1))?;
            let unrealised = pnl.checked_sub(p.realised_paise.unwrap_or(0))?;
            Some(MtmRow { key: p.key.clone(), ltp_paise: ltp, pnl_paise: pnl, unrealised_paise: unrealised })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pnl_identity() {
        // Bought 1 lot CRUDEOIL at 5123.00 (multiplier 100), LTP 5130.00: +700 rupees.
        assert_eq!(position_pnl(51_230_000, 0, 1, 513_000, 100), Some(70_000));
        // Bought 65 at 100.00, sold 65 at 110.00, flat: +650 rupees realised.
        assert_eq!(position_pnl(650_000, 715_000, 0, 999_999, 1), Some(65_000));
        // Short 65 at 110.00, LTP 100.00: +650.
        assert_eq!(position_pnl(0, 715_000, -65, 10_000, 1), Some(65_000));
        assert_eq!(position_pnl(0, 0, i64::MAX, i64::MAX, 2), None);
    }

    #[test]
    fn mtm_rows_use_realised() {
        let row = PositionRow {
            key: "live:MCX:CRUDEOIL18DEC26FUT:NRML".into(),
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            brsymbol: "CRUDEOIL26DECFUT".into(),
            brexchange: "MCX".into(),
            symbol_mapped: true,
            token: Some(147523591),
            product: "NRML".into(),
            net_qty: 1,
            overnight_qty: 0,
            multiplier: 100,
            buy_qty: 2,
            sell_qty: 1,
            buy_value_paise: 102_400_000,
            sell_value_paise: 51_300_000,
            buy_avg_paise: None,
            sell_avg_paise: None,
            avg_price_paise: None,
            ltp_paise: None,
            pnl_paise: None,
            realised_paise: Some(100_000),
            unrealised_paise: None,
            multiplier_missing: false,
        };
        let mut ltps = HashMap::new();
        ltps.insert(147523591u32, 512_000);
        let rows = mtm_rows(&[row.clone()], &ltps);
        assert_eq!(rows.len(), 1);
        // (513000.00 - 1024000.00) + 1 * 5120.00 * 100 = 1000.00 rupees.
        assert_eq!(rows[0].pnl_paise, 100_000);
        assert_eq!(rows[0].unrealised_paise, 0);
        assert!(mtm_rows(&[row], &HashMap::new()).is_empty());
    }
}
