//! Paper day rollover and MIS square-off (owner: AGENT STREAM). Spec section 9.
//!
//! Rollover runs on startup and on the first event of a new IST trading day
//! (also a one-shot timer at 06:00 IST): cancel stale DAY orders with "Expired
//! at end of day", move CNC net quantity into `paper_holdings` (T+1
//! simplification), carry NRML positions as overnight, journal
//! `PaperDayRolledOver`. Idempotent.
//!
//! Carried positions are restated as a fresh day: the open quantity at its
//! cost, realised zero (yesterday's realised P&L is already in the account
//! total). Flat positions of the previous day are removed.
//!
//! Some open positions are settled instead of carried, at the last known price
//! (the latest streamed LTP passed in by the engine, else the last fill price):
//! - futures and options whose expiry is before the new day, or derivatives
//!   (NFO, BFO, MCX) that are no longer in the master contract: they can no
//!   longer be traded or priced, so carrying them would freeze their margin
//!   and P&L forever;
//! - MIS positions still open (the app was closed at square-off time): MIS
//!   never survives the day.
//!
//! Settling books the realised P&L, releases the margin, deletes the position
//! and writes a ledger row.
//!
//! MIS square-off: one-shot timers per exchange (NSE, BSE, NFO, BFO 15:20 IST;
//! MCX 23:20 or 23:45 per `clock::mcx_squareoff_ist`) close open MIS positions
//! with MARKET orders and cancel pending MIS orders. Idempotent.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveTime};
use rusqlite::{params, Connection, OptionalExtension};

use crate::clock::{format_date, is_weekend, mcx_squareoff_ist, parse_date};
use crate::error::AppResult;
use crate::money::Paise;
use crate::types::Action;

use super::store::{self, HoldingDbRow};

/// Exchanges that get a MIS square-off.
pub const SQUAREOFF_EXCHANGES: [&str; 5] = ["NSE", "BSE", "NFO", "BFO", "MCX"];

/// Message on orders cancelled by the rollover.
pub const EXPIRED_MESSAGE: &str = "Expired at end of day";

/// Summary of one rollover.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolloverReport {
    /// False when the account was already on `to_day` (nothing changed).
    pub ran: bool,
    pub from_day: String,
    pub to_day: String,
    pub cancelled_orders: u32,
    pub holdings_moved: u32,
    pub positions_carried: u32,
    /// Expired derivatives and leftover MIS positions closed at the last price.
    pub positions_settled: u32,
    /// Realised P&L booked by those settlements.
    pub settled_realised_paise: Paise,
}

/// Latest known prices by (exchange, symbol), supplied by the engine.
pub type LastPrices = HashMap<(String, String), Paise>;

/// Exchanges whose instruments expire.
const DERIVATIVE_EXCHANGES: [&str; 3] = ["NFO", "BFO", "MCX"];

/// Why an open position is settled at the rollover instead of carried.
fn settle_reason(conn: &Connection, p: &store::PositionDbRow, to_day: NaiveDate) -> AppResult<Option<&'static str>> {
    if p.product == "MIS" {
        return Ok(Some("misSettled"));
    }
    if !DERIVATIVE_EXCHANGES.contains(&p.exchange.as_str()) {
        return Ok(None);
    }
    let row: Option<Option<String>> = conn
        .query_row(
            "SELECT expiry FROM instruments WHERE exchange = ?1 AND symbol = ?2",
            params![p.exchange, p.symbol],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match row {
        Some(Some(expiry)) => parse_date(&expiry).filter(|e| *e < to_day).map(|_| "expirySettled"),
        Some(None) => None,
        None => {
            // Gone from a loaded master contract: the contract has expired.
            let loaded: i64 = conn.query_row("SELECT COUNT(*) FROM instruments", [], |r| r.get(0))?;
            (loaded > 0).then_some("expirySettled")
        }
    })
}

/// MIS square-off time (IST) for an exchange on a date.
pub fn squareoff_time(exchange: &str, date: NaiveDate) -> Option<NaiveTime> {
    if is_weekend(date) {
        return None;
    }
    match exchange {
        "NSE" | "BSE" | "NFO" | "BFO" => NaiveTime::from_hms_opt(15, 20, 0),
        "MCX" => Some(mcx_squareoff_ist(date)),
        _ => None,
    }
}

/// Runs the rollover inside the caller's transaction. A second call for the
/// same `to_day` changes nothing. `prices` are the latest streamed prices used
/// to settle expired derivatives and leftover MIS positions.
pub fn rollover(conn: &Connection, to_day: NaiveDate, now_ms: i64, prices: &LastPrices) -> AppResult<RolloverReport> {
    let acc = store::load_account(conn)?;
    let from = parse_date(&acc.current_trading_day);
    let to_text = format_date(to_day);
    if from.is_some_and(|f| f >= to_day) {
        return Ok(RolloverReport {
            ran: false,
            from_day: acc.current_trading_day.clone(),
            to_day: acc.current_trading_day,
            ..RolloverReport::default()
        });
    }
    let epoch = acc.account_epoch;
    let mut report = RolloverReport { ran: true, from_day: acc.current_trading_day.clone(), to_day: to_text.clone(), ..Default::default() };

    // 1. Stale DAY orders expire.
    report.cancelled_orders = conn.execute(
        "UPDATE paper_orders SET status = 'CANCELLED', status_message = ?1, margin_blocked_paise = 0, updated_at_ms = ?2
         WHERE account_epoch = ?3 AND status IN ('OPEN', 'TRIGGER PENDING') AND trading_day < ?4",
        params![EXPIRED_MESSAGE, now_ms, epoch, to_text],
    )? as u32;

    // 2. Positions.
    for p in store::positions(conn, epoch)? {
        let net = p.net_qty();
        if p.product == "CNC" && net > 0 {
            let state = p.state();
            let mut h = store::load_holding(conn, epoch, &p.exchange, &p.symbol)?.unwrap_or(HoldingDbRow {
                account_epoch: epoch,
                symbol: p.symbol.clone(),
                exchange: p.exchange.clone(),
                quantity: 0,
                cost_paise: 0,
                last_price_paise: None,
                updated_at_ms: now_ms,
            });
            h.quantity += net;
            h.cost_paise += state.open_cost();
            h.last_price_paise = p.last_price_paise.or(h.last_price_paise);
            h.updated_at_ms = now_ms;
            store::save_holding(conn, &h)?;
            store::delete_position(conn, &p)?;
            report.holdings_moved += 1;
        } else if net == 0 {
            store::delete_position(conn, &p)?;
        } else if let Some(kind) = settle_reason(conn, &p, to_day)? {
            let mut state = p.state();
            let price = prices
                .get(&(p.exchange.clone(), p.symbol.clone()))
                .copied()
                .or(p.last_price_paise)
                .or_else(|| state.average_open_price())
                .unwrap_or(0);
            let close = if net > 0 { Action::Sell } else { Action::Buy };
            let effect = state.apply_fill(close, net.abs(), price);
            let realised = effect.realised_delta_paise;
            if realised != 0 {
                store::add_realised(conn, realised, now_ms)?;
            }
            let note = format!("{} {} {} settled at {} paise", p.symbol, p.exchange, p.product, price);
            store::ledger(conn, epoch, now_ms, kind, realised, Some(&p.symbol), Some(&note))?;
            store::delete_position(conn, &p)?;
            report.positions_settled += 1;
            report.settled_realised_paise += realised;
        } else {
            let mut carried = p.clone();
            carried.set_state(&p.state().carried());
            carried.overnight_qty = net;
            carried.trading_day = to_text.clone();
            carried.updated_at_ms = now_ms;
            store::upsert_position(conn, &carried)?;
            report.positions_carried += 1;
        }
    }

    // 3. The account moves to the new day.
    conn.execute(
        "UPDATE paper_account SET current_trading_day = ?1, updated_at_ms = ?2 WHERE id = 1",
        params![to_text, now_ms],
    )?;
    store::refresh_used_margin(conn, epoch, now_ms)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::temp_db;
    use crate::paper::store::{PaperOrderRow, PositionDbRow};

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn squareoff_schedule() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert_eq!(squareoff_time("NFO", d(2026, 12, 10)), Some(t(15, 20)));
        assert_eq!(squareoff_time("BSE", d(2026, 12, 10)), Some(t(15, 20)));
        assert_eq!(squareoff_time("MCX", d(2026, 12, 10)), Some(t(23, 45)));
        assert_eq!(squareoff_time("MCX", d(2026, 7, 1)), Some(t(23, 20)));
        assert_eq!(squareoff_time("MCX", d(2026, 12, 12)), None);
        assert_eq!(squareoff_time("CDS", d(2026, 12, 10)), None);
    }

    fn position(product: &str, symbol: &str, buy: i64, sell: i64, price: i64) -> PositionDbRow {
        PositionDbRow {
            account_epoch: 1,
            symbol: symbol.into(),
            exchange: if product == "CNC" { "NSE".into() } else { "NFO".into() },
            product: product.into(),
            token: 1,
            multiplier: 1,
            buy_qty: buy,
            sell_qty: sell,
            buy_value_paise: buy * price,
            sell_value_paise: sell * price,
            overnight_qty: 0,
            realised_paise: 0,
            margin_blocked_paise: 5_000,
            last_price_paise: Some(price),
            trading_day: "2026-12-10".into(),
            updated_at_ms: 0,
        }
    }

    #[test]
    fn rollover_is_idempotent() {
        let (_dir, db, _clock) = temp_db();
        db.write_blocking(|tx| {
            store::upsert_position(tx, &position("CNC", "SBIN", 10, 0, 80_000))?;
            store::upsert_position(tx, &position("NRML", "NIFTY29DEC26FUT", 0, 50, 2_600_000))?;
            store::upsert_position(tx, &position("MIS", "BANKNIFTY29DEC26FUT", 30, 30, 5_000_000))?;
            store::insert_order(
                tx,
                &PaperOrderRow {
                    order_id: "PAPER-20261210-000001".into(),
                    account_epoch: 1,
                    trading_day: "2026-12-10".into(),
                    tag: None,
                    symbol: "SBIN".into(),
                    exchange: "NSE".into(),
                    token: 1,
                    action: "BUY".into(),
                    quantity: 1,
                    filled_quantity: 0,
                    average_price_paise: None,
                    price_type: "LIMIT".into(),
                    product: "CNC".into(),
                    price_paise: Some(70_000),
                    trigger_paise: None,
                    status: "OPEN".into(),
                    status_message: None,
                    margin_blocked_paise: 70_000,
                    eligible_at_ms: 0,
                    modify_count: 0,
                    created_at_ms: 0,
                    updated_at_ms: 0,
                },
            )?;
            store::refresh_used_margin(tx, 1, 0)?;
            Ok(())
        })
        .unwrap();

        let r1 = db.write_blocking(|tx| rollover(tx, d(2026, 12, 11), 99, &LastPrices::new())).unwrap();
        assert_eq!(
            r1,
            RolloverReport {
                ran: true,
                from_day: "2026-12-10".into(),
                to_day: "2026-12-11".into(),
                cancelled_orders: 1,
                holdings_moved: 1,
                positions_carried: 1,
                positions_settled: 0,
                settled_realised_paise: 0,
            }
        );
        let snapshot = |db: &crate::db::Db| {
            db.read_blocking(|c| {
                Ok((
                    store::load_account(c)?,
                    store::positions(c, 1)?,
                    store::holdings(c, 1)?,
                    store::get_order(c, "PAPER-20261210-000001")?.unwrap(),
                ))
            })
            .unwrap()
        };
        let (acc, pos, hold, order) = snapshot(&db);
        assert_eq!(acc.current_trading_day, "2026-12-11");
        assert_eq!(order.status, "CANCELLED");
        assert_eq!(order.status_message.as_deref(), Some(EXPIRED_MESSAGE));
        assert_eq!(order.margin_blocked_paise, 0);
        // CNC moved to holdings at cost; the flat MIS row is gone; NRML carried.
        assert_eq!(hold.len(), 1);
        assert_eq!((hold[0].quantity, hold[0].cost_paise), (10, 800_000));
        assert_eq!(pos.len(), 1);
        assert_eq!(pos[0].product, "NRML");
        assert_eq!((pos[0].overnight_qty, pos[0].net_qty(), pos[0].realised_paise), (-50, -50, 0));
        // Used margin: NRML block plus holdings cost.
        assert_eq!(acc.used_margin_paise, 5_000 + 800_000);

        // Second call for the same day: nothing changes.
        let r2 = db.write_blocking(|tx| rollover(tx, d(2026, 12, 11), 200, &LastPrices::new())).unwrap();
        assert!(!r2.ran);
        assert_eq!(snapshot(&db), (acc, pos, hold, order));
        // An older day changes nothing either.
        assert!(!db.write_blocking(|tx| rollover(tx, d(2026, 12, 9), 300, &LastPrices::new())).unwrap().ran);
    }

    #[test]
    fn rollover_settles_expired_derivatives_and_leftover_mis() {
        let (_dir, db, _clock) = temp_db();
        db.write_blocking(|tx| {
            // The master contract still has the expired future (expiry 2026-12-10)
            // and a later one.
            for (sym, expiry, token) in [("NIFTY10DEC26FUT", "2026-12-10", 11), ("NIFTY29DEC26FUT", "2026-12-29", 12)] {
                tx.execute(
                    "INSERT INTO instruments (symbol, exchange, brsymbol, brexchange, token, name, expiry,
                       instrument_type, segment, lot_size, tick_size, tick_size_paise, tradable)
                     VALUES (?1, 'NFO', ?1, 'NFO', ?2, 'NIFTY', ?3, 'FUT', 'NFO-FUT', 65, 0.1, 10, 1)",
                    params![sym, token, expiry],
                )?;
            }
            // Long 65 of the expired future bought at 26,000.00, 1,50,000.00 blocked.
            let mut expired = position("NRML", "NIFTY10DEC26FUT", 65, 0, 2_600_000);
            expired.margin_blocked_paise = 15_000_000;
            store::upsert_position(tx, &expired)?;
            // A live NRML future is carried.
            store::upsert_position(tx, &position("NRML", "NIFTY29DEC26FUT", 65, 0, 2_610_000))?;
            // A MIS short left open is settled at its last price.
            let mut mis = position("MIS", "NIFTY29DEC26FUT", 0, 65, 2_620_000);
            mis.last_price_paise = Some(2_600_000);
            store::upsert_position(tx, &mis)?;
            store::refresh_used_margin(tx, 1, 0)?;
            Ok(())
        })
        .unwrap();
        let mut prices = LastPrices::new();
        prices.insert(("NFO".into(), "NIFTY10DEC26FUT".into()), 2_590_000);
        let r = db.write_blocking(move |tx| rollover(tx, d(2026, 12, 11), 99, &prices)).unwrap();
        assert_eq!((r.positions_settled, r.positions_carried), (2, 1));
        // Expired long: (25,900 - 26,000) * 65 = -6,500.00. MIS short: (26,200 - 26,000) * 65 = +13,000.00.
        assert_eq!(r.settled_realised_paise, -650_000 + 1_300_000);
        let (acc, pos) = db.read_blocking(|c| Ok((store::load_account(c)?, store::positions(c, 1)?))).unwrap();
        assert_eq!(pos.len(), 1);
        assert_eq!((pos[0].symbol.as_str(), pos[0].product.as_str()), ("NIFTY29DEC26FUT", "NRML"));
        assert_eq!(acc.realised_total_paise, 650_000);
        // Only the carried position keeps a block.
        assert_eq!(acc.used_margin_paise, 5_000);
    }
}
