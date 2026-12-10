//! Paper persistence (owner: AGENT STREAM). Spec sections 9 and 11.
//!
//! Row types and SQL for `paper_account`, `paper_orders`, `paper_trades`,
//! `paper_positions`, `paper_holdings`, `paper_ledger`, `paper_config`. Every
//! function takes a connection or the caller's transaction; the actor groups
//! them into one transaction per change. Views filter by `account_epoch`.
//! Ids: orders `PAPER-YYYYMMDD-NNNNNN`, trades `PT-YYYYMMDD-NNNNNN`, sequences
//! in `order_counters` (`paper_order_seq`, `paper_trade_seq`).
//!
//! `paper_holdings.cost_paise` holds the total cost of the holding (the
//! average is derived for display), so partial sales release exact amounts.

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::error::{AppError, AppResult};
use crate::money::Paise;
use crate::types::{Action, OrderRequest, PriceType, Product};

use super::netting::PositionState;

/// Order statuses that are still working.
pub const WORKING: [&str; 2] = ["OPEN", "TRIGGER PENDING"];

/// `paper_account` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub capital_paise: Paise,
    pub used_margin_paise: Paise,
    pub realised_total_paise: Paise,
    pub current_trading_day: String,
    pub account_epoch: i64,
    pub updated_at_ms: i64,
}

/// `paper_orders` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperOrderRow {
    pub order_id: String,
    pub account_epoch: i64,
    pub trading_day: String,
    pub tag: Option<String>,
    pub symbol: String,
    pub exchange: String,
    pub token: u32,
    pub action: String,
    pub quantity: i64,
    pub filled_quantity: i64,
    pub average_price_paise: Option<Paise>,
    pub price_type: String,
    pub product: String,
    pub price_paise: Option<Paise>,
    pub trigger_paise: Option<Paise>,
    pub status: String,
    pub status_message: Option<String>,
    pub margin_blocked_paise: Paise,
    pub eligible_at_ms: i64,
    pub modify_count: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl PaperOrderRow {
    pub fn is_working(&self) -> bool {
        WORKING.contains(&self.status.as_str())
    }

    pub fn action(&self) -> Action {
        Action::parse(&self.action).unwrap_or(Action::Buy)
    }

    pub fn price_type(&self) -> PriceType {
        PriceType::parse(&self.price_type).unwrap_or(PriceType::Limit)
    }

    /// The order as an OpenAlgo request (for modify merges).
    pub fn request(&self) -> OrderRequest {
        OrderRequest {
            symbol: self.symbol.clone(),
            exchange: self.exchange.clone(),
            action: self.action(),
            quantity: self.quantity,
            price_type: self.price_type(),
            product: Product::parse(&self.product).unwrap_or(Product::Nrml),
            price_paise: self.price_paise,
            trigger_price_paise: self.trigger_paise,
        }
    }
}

/// `paper_positions` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionDbRow {
    pub account_epoch: i64,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub token: u32,
    pub multiplier: i64,
    pub buy_qty: i64,
    pub sell_qty: i64,
    pub buy_value_paise: Paise,
    pub sell_value_paise: Paise,
    pub overnight_qty: i64,
    pub realised_paise: Paise,
    pub margin_blocked_paise: Paise,
    pub last_price_paise: Option<Paise>,
    pub trading_day: String,
    pub updated_at_ms: i64,
}

impl PositionDbRow {
    pub fn state(&self) -> PositionState {
        PositionState {
            buy_qty: self.buy_qty,
            sell_qty: self.sell_qty,
            buy_value_paise: self.buy_value_paise,
            sell_value_paise: self.sell_value_paise,
            realised_paise: self.realised_paise,
            multiplier: self.multiplier,
        }
    }

    pub fn set_state(&mut self, s: &PositionState) {
        self.buy_qty = s.buy_qty;
        self.sell_qty = s.sell_qty;
        self.buy_value_paise = s.buy_value_paise;
        self.sell_value_paise = s.sell_value_paise;
        self.realised_paise = s.realised_paise;
    }

    pub fn net_qty(&self) -> i64 {
        self.buy_qty - self.sell_qty
    }
}

/// `paper_holdings` row (`cost_paise` is the total cost).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingDbRow {
    pub account_epoch: i64,
    pub symbol: String,
    pub exchange: String,
    pub quantity: i64,
    pub cost_paise: Paise,
    pub last_price_paise: Option<Paise>,
    pub updated_at_ms: i64,
}

/// `paper_trades` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeDbRow {
    pub trade_id: String,
    pub order_id: String,
    pub account_epoch: i64,
    pub trading_day: String,
    pub symbol: String,
    pub exchange: String,
    pub action: String,
    pub quantity: i64,
    pub price_paise: Paise,
    pub product: String,
    pub filled_at_ms: i64,
}

/// Paper engine settings from `paper_config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaperConfig {
    pub capital_paise: Paise,
    pub slippage_ticks: i64,
    pub latency_ms: i64,
}

impl Default for PaperConfig {
    fn default() -> Self {
        PaperConfig { capital_paise: 1_000_000_000, slippage_ticks: 0, latency_ms: 250 }
    }
}

pub fn load_account(conn: &Connection) -> AppResult<AccountRow> {
    conn.query_row(
        "SELECT capital_paise, used_margin_paise, realised_total_paise, current_trading_day, account_epoch, updated_at_ms
         FROM paper_account WHERE id = 1",
        [],
        |r| {
            Ok(AccountRow {
                capital_paise: r.get(0)?,
                used_margin_paise: r.get(1)?,
                realised_total_paise: r.get(2)?,
                current_trading_day: r.get(3)?,
                account_epoch: r.get(4)?,
                updated_at_ms: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::internal("The paper account row is missing. Restart the app."))
}

pub fn load_config(conn: &Connection) -> AppResult<PaperConfig> {
    let mut cfg = PaperConfig::default();
    let mut stmt = conn.prepare("SELECT key, value FROM paper_config")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (k, v) = row?;
        let Ok(n) = v.trim().parse::<i64>() else { continue };
        match k.as_str() {
            "capital_paise" if n > 0 => cfg.capital_paise = n,
            "slippage_ticks" if n >= 0 => cfg.slippage_ticks = n,
            "latency_ms" if n >= 0 => cfg.latency_ms = n,
            _ => {}
        }
    }
    Ok(cfg)
}

const ORDER_COLS: &str = "order_id, account_epoch, trading_day, tag, symbol, exchange, token, action, quantity, \
     filled_quantity, average_price_paise, price_type, product, price_paise, trigger_paise, status, status_message, \
     margin_blocked_paise, eligible_at_ms, modify_count, created_at_ms, updated_at_ms";

fn order_from_row(r: &Row<'_>) -> rusqlite::Result<PaperOrderRow> {
    Ok(PaperOrderRow {
        order_id: r.get(0)?,
        account_epoch: r.get(1)?,
        trading_day: r.get(2)?,
        tag: r.get(3)?,
        symbol: r.get(4)?,
        exchange: r.get(5)?,
        token: r.get::<_, i64>(6)? as u32,
        action: r.get(7)?,
        quantity: r.get(8)?,
        filled_quantity: r.get(9)?,
        average_price_paise: r.get(10)?,
        price_type: r.get(11)?,
        product: r.get(12)?,
        price_paise: r.get(13)?,
        trigger_paise: r.get(14)?,
        status: r.get(15)?,
        status_message: r.get(16)?,
        margin_blocked_paise: r.get(17)?,
        eligible_at_ms: r.get(18)?,
        modify_count: r.get(19)?,
        created_at_ms: r.get(20)?,
        updated_at_ms: r.get(21)?,
    })
}

fn query_orders(conn: &Connection, where_sql: &str, args: impl rusqlite::Params) -> AppResult<Vec<PaperOrderRow>> {
    let sql = format!("SELECT {ORDER_COLS} FROM paper_orders WHERE {where_sql} ORDER BY created_at_ms, order_id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(args, order_from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Working orders (OPEN, TRIGGER PENDING) of the current epoch.
pub fn load_working_orders(conn: &Connection, epoch: i64) -> AppResult<Vec<PaperOrderRow>> {
    query_orders(conn, "account_epoch = ?1 AND status IN ('OPEN', 'TRIGGER PENDING')", params![epoch])
}

/// The orderbook: orders of the trading day plus any still working.
pub fn orders_for_day(conn: &Connection, epoch: i64, day: &str) -> AppResult<Vec<PaperOrderRow>> {
    query_orders(
        conn,
        "account_epoch = ?1 AND (trading_day = ?2 OR status IN ('OPEN', 'TRIGGER PENDING'))",
        params![epoch, day],
    )
}

pub fn get_order(conn: &Connection, order_id: &str) -> AppResult<Option<PaperOrderRow>> {
    Ok(query_orders(conn, "order_id = ?1", params![order_id])?.into_iter().next())
}

pub fn insert_order(conn: &Connection, o: &PaperOrderRow) -> AppResult<()> {
    conn.execute(
        &format!(
            "INSERT INTO paper_orders ({ORDER_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)"
        ),
        params![
            o.order_id,
            o.account_epoch,
            o.trading_day,
            o.tag,
            o.symbol,
            o.exchange,
            o.token as i64,
            o.action,
            o.quantity,
            o.filled_quantity,
            o.average_price_paise,
            o.price_type,
            o.product,
            o.price_paise,
            o.trigger_paise,
            o.status,
            o.status_message,
            o.margin_blocked_paise,
            o.eligible_at_ms,
            o.modify_count,
            o.created_at_ms,
            o.updated_at_ms
        ],
    )?;
    Ok(())
}

/// Writes every mutable column of an existing order.
pub fn update_order(conn: &Connection, o: &PaperOrderRow) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE paper_orders SET token = ?2, quantity = ?3, filled_quantity = ?4, average_price_paise = ?5,
           price_type = ?6, price_paise = ?7, trigger_paise = ?8, status = ?9, status_message = ?10,
           margin_blocked_paise = ?11, eligible_at_ms = ?12, modify_count = ?13, updated_at_ms = ?14
         WHERE order_id = ?1",
        params![
            o.order_id,
            o.token as i64,
            o.quantity,
            o.filled_quantity,
            o.average_price_paise,
            o.price_type,
            o.price_paise,
            o.trigger_paise,
            o.status,
            o.status_message,
            o.margin_blocked_paise,
            o.eligible_at_ms,
            o.modify_count,
            o.updated_at_ms
        ],
    )?;
    if n != 1 {
        return Err(AppError::internal(format!("Paper order {} was not found for update.", o.order_id)));
    }
    Ok(())
}

/// Like [`update_order`], but only while the stored order is still working
/// (OPEN or TRIGGER PENDING). Fails, so the caller's transaction rolls back,
/// when another writer already filled, cancelled or expired it: a stale
/// in-memory copy can never be filled or cancelled twice.
pub fn update_working_order(conn: &Connection, o: &PaperOrderRow) -> AppResult<()> {
    let status: Option<String> = conn
        .query_row("SELECT status FROM paper_orders WHERE order_id = ?1", [&o.order_id], |r| r.get(0))
        .optional()?;
    match status.as_deref() {
        Some("OPEN") | Some("TRIGGER PENDING") => update_order(conn, o),
        Some(other) => Err(AppError::internal(format!(
            "Paper order {} is already {other}; the change was not applied.",
            o.order_id
        ))),
        None => Err(AppError::internal(format!("Paper order {} was not found for update.", o.order_id))),
    }
}

fn next_seq(conn: &Connection, name: &str) -> AppResult<i64> {
    let n = conn.execute("UPDATE order_counters SET value = value + 1 WHERE name = ?1", [name])?;
    if n == 0 {
        conn.execute("INSERT INTO order_counters (name, value) VALUES (?1, 1)", [name])?;
    }
    Ok(conn.query_row("SELECT value FROM order_counters WHERE name = ?1", [name], |r| r.get(0))?)
}

/// Next `PAPER-YYYYMMDD-NNNNNN` id (increments the sequence in the caller's transaction).
pub fn next_order_id(conn: &Connection, yyyymmdd: &str) -> AppResult<String> {
    Ok(format!("PAPER-{yyyymmdd}-{:06}", next_seq(conn, "paper_order_seq")?))
}

/// Next `PT-YYYYMMDD-NNNNNN` id.
pub fn next_trade_id(conn: &Connection, yyyymmdd: &str) -> AppResult<String> {
    Ok(format!("PT-{yyyymmdd}-{:06}", next_seq(conn, "paper_trade_seq")?))
}

const POSITION_COLS: &str = "account_epoch, symbol, exchange, product, token, multiplier, buy_qty, sell_qty, \
     buy_value_paise, sell_value_paise, overnight_qty, realised_paise, margin_blocked_paise, last_price_paise, \
     trading_day, updated_at_ms";

fn position_from_row(r: &Row<'_>) -> rusqlite::Result<PositionDbRow> {
    Ok(PositionDbRow {
        account_epoch: r.get(0)?,
        symbol: r.get(1)?,
        exchange: r.get(2)?,
        product: r.get(3)?,
        token: r.get::<_, i64>(4)? as u32,
        multiplier: r.get(5)?,
        buy_qty: r.get(6)?,
        sell_qty: r.get(7)?,
        buy_value_paise: r.get(8)?,
        sell_value_paise: r.get(9)?,
        overnight_qty: r.get(10)?,
        realised_paise: r.get(11)?,
        margin_blocked_paise: r.get(12)?,
        last_price_paise: r.get(13)?,
        trading_day: r.get(14)?,
        updated_at_ms: r.get(15)?,
    })
}

pub fn positions(conn: &Connection, epoch: i64) -> AppResult<Vec<PositionDbRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {POSITION_COLS} FROM paper_positions WHERE account_epoch = ?1 ORDER BY exchange, symbol, product"
    ))?;
    let rows = stmt.query_map([epoch], position_from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn load_position(
    conn: &Connection,
    epoch: i64,
    exchange: &str,
    symbol: &str,
    product: &str,
) -> AppResult<Option<PositionDbRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {POSITION_COLS} FROM paper_positions
                 WHERE account_epoch = ?1 AND exchange = ?2 AND symbol = ?3 AND product = ?4"
            ),
            params![epoch, exchange, symbol, product],
            position_from_row,
        )
        .optional()?)
}

pub fn upsert_position(conn: &Connection, p: &PositionDbRow) -> AppResult<()> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO paper_positions ({POSITION_COLS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
        ),
        params![
            p.account_epoch,
            p.symbol,
            p.exchange,
            p.product,
            p.token as i64,
            p.multiplier,
            p.buy_qty,
            p.sell_qty,
            p.buy_value_paise,
            p.sell_value_paise,
            p.overnight_qty,
            p.realised_paise,
            p.margin_blocked_paise,
            p.last_price_paise,
            p.trading_day,
            p.updated_at_ms
        ],
    )?;
    Ok(())
}

pub fn delete_position(conn: &Connection, p: &PositionDbRow) -> AppResult<()> {
    conn.execute(
        "DELETE FROM paper_positions WHERE account_epoch = ?1 AND exchange = ?2 AND symbol = ?3 AND product = ?4",
        params![p.account_epoch, p.exchange, p.symbol, p.product],
    )?;
    Ok(())
}

fn holding_from_row(r: &Row<'_>) -> rusqlite::Result<HoldingDbRow> {
    Ok(HoldingDbRow {
        account_epoch: r.get(0)?,
        symbol: r.get(1)?,
        exchange: r.get(2)?,
        quantity: r.get(3)?,
        cost_paise: r.get(4)?,
        last_price_paise: r.get(5)?,
        updated_at_ms: r.get(6)?,
    })
}

const HOLDING_COLS: &str = "account_epoch, symbol, exchange, quantity, cost_paise, last_price_paise, updated_at_ms";

pub fn holdings(conn: &Connection, epoch: i64) -> AppResult<Vec<HoldingDbRow>> {
    let mut stmt = conn
        .prepare(&format!("SELECT {HOLDING_COLS} FROM paper_holdings WHERE account_epoch = ?1 ORDER BY exchange, symbol"))?;
    let rows = stmt.query_map([epoch], holding_from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn load_holding(conn: &Connection, epoch: i64, exchange: &str, symbol: &str) -> AppResult<Option<HoldingDbRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {HOLDING_COLS} FROM paper_holdings WHERE account_epoch = ?1 AND exchange = ?2 AND symbol = ?3"),
            params![epoch, exchange, symbol],
            holding_from_row,
        )
        .optional()?)
}

/// Writes a holding, or deletes it when its quantity is zero.
pub fn save_holding(conn: &Connection, h: &HoldingDbRow) -> AppResult<()> {
    if h.quantity <= 0 {
        conn.execute(
            "DELETE FROM paper_holdings WHERE account_epoch = ?1 AND exchange = ?2 AND symbol = ?3",
            params![h.account_epoch, h.exchange, h.symbol],
        )?;
        return Ok(());
    }
    conn.execute(
        &format!("INSERT OR REPLACE INTO paper_holdings ({HOLDING_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"),
        params![h.account_epoch, h.symbol, h.exchange, h.quantity, h.cost_paise, h.last_price_paise, h.updated_at_ms],
    )?;
    Ok(())
}

pub fn insert_trade(conn: &Connection, t: &TradeDbRow) -> AppResult<()> {
    conn.execute(
        "INSERT INTO paper_trades (trade_id, order_id, account_epoch, trading_day, symbol, exchange, action, quantity,
           price_paise, product, filled_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            t.trade_id,
            t.order_id,
            t.account_epoch,
            t.trading_day,
            t.symbol,
            t.exchange,
            t.action,
            t.quantity,
            t.price_paise,
            t.product,
            t.filled_at_ms
        ],
    )?;
    Ok(())
}

pub fn trades_for_day(conn: &Connection, epoch: i64, day: &str) -> AppResult<Vec<TradeDbRow>> {
    let mut stmt = conn.prepare(
        "SELECT trade_id, order_id, account_epoch, trading_day, symbol, exchange, action, quantity, price_paise, product,
                filled_at_ms
         FROM paper_trades WHERE account_epoch = ?1 AND trading_day = ?2 ORDER BY filled_at_ms, trade_id",
    )?;
    let rows = stmt.query_map(params![epoch, day], |r| {
        Ok(TradeDbRow {
            trade_id: r.get(0)?,
            order_id: r.get(1)?,
            account_epoch: r.get(2)?,
            trading_day: r.get(3)?,
            symbol: r.get(4)?,
            exchange: r.get(5)?,
            action: r.get(6)?,
            quantity: r.get(7)?,
            price_paise: r.get(8)?,
            product: r.get(9)?,
            filled_at_ms: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Appends a ledger row.
pub fn ledger(
    conn: &Connection,
    epoch: i64,
    at_ms: i64,
    kind: &str,
    amount_paise: Paise,
    reference: Option<&str>,
    note: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO paper_ledger (account_epoch, at_ms, kind, amount_paise, ref, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![epoch, at_ms, kind, amount_paise, reference, note],
    )?;
    Ok(())
}

/// Sum of ledger rows of a kind since `since_ms` (for "realised today").
pub fn ledger_sum_since(conn: &Connection, epoch: i64, kind: &str, since_ms: i64) -> AppResult<Paise> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(amount_paise), 0) FROM paper_ledger WHERE account_epoch = ?1 AND kind = ?2 AND at_ms >= ?3",
        params![epoch, kind, since_ms],
        |r| r.get(0),
    )?)
}

/// Recomputes `used_margin_paise` from its parts (working order blocks,
/// position blocks, holdings cost) and stores it. Returns the new value.
pub fn refresh_used_margin(conn: &Connection, epoch: i64, now_ms: i64) -> AppResult<Paise> {
    let used: Paise = conn.query_row(
        "SELECT
           (SELECT COALESCE(SUM(margin_blocked_paise), 0) FROM paper_orders
             WHERE account_epoch = ?1 AND status IN ('OPEN', 'TRIGGER PENDING'))
         + (SELECT COALESCE(SUM(margin_blocked_paise), 0) FROM paper_positions WHERE account_epoch = ?1)
         + (SELECT COALESCE(SUM(cost_paise), 0) FROM paper_holdings WHERE account_epoch = ?1)",
        [epoch],
        |r| r.get(0),
    )?;
    conn.execute("UPDATE paper_account SET used_margin_paise = ?1, updated_at_ms = ?2 WHERE id = 1", params![used, now_ms])?;
    Ok(used)
}

/// Adds realised P&L to the account total.
pub fn add_realised(conn: &Connection, delta: Paise, now_ms: i64) -> AppResult<()> {
    conn.execute(
        "UPDATE paper_account SET realised_total_paise = realised_total_paise + ?1, updated_at_ms = ?2 WHERE id = 1",
        params![delta, now_ms],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::temp_db;

    #[test]
    fn ids_config_and_account() {
        let (_dir, db, _clock) = temp_db();
        let (a, b, t, cfg, acc) = db
            .write_blocking(|tx| {
                Ok((
                    next_order_id(tx, "20261210")?,
                    next_order_id(tx, "20261210")?,
                    next_trade_id(tx, "20261210")?,
                    load_config(tx)?,
                    load_account(tx)?,
                ))
            })
            .unwrap();
        assert_eq!(a, "PAPER-20261210-000001");
        assert_eq!(b, "PAPER-20261210-000002");
        assert_eq!(t, "PT-20261210-000001");
        assert_eq!(cfg, PaperConfig { capital_paise: 1_000_000_000, slippage_ticks: 0, latency_ms: 250 });
        assert_eq!(acc.capital_paise, 1_000_000_000);
        assert_eq!(acc.account_epoch, 1);
        assert_eq!(acc.current_trading_day, "2026-12-10");
    }
}
