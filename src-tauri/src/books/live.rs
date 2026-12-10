//! LIVE books from Kite (owner: AGENT KITE). Spec section 7.
//!
//! Maps Kite rows to IPC rows. Symbols are mapped back to OpenAlgo through
//! `(brexchange, brsymbol)`; unmapped rows keep Kite's tradingsymbol with
//! `symbolMapped: false` and are never dropped.

use std::sync::Arc;

use crate::clock::parse_ist_datetime;
use crate::error::{AppError, AppResult};
use crate::kite::rest::{KiteHolding, KiteMargins, KiteOrder, KitePosition, KiteSegmentMargins, KiteTrade};
use crate::kite::session::SessionHandle;
use crate::kite::{KiteAuth, KiteClient, KiteError, OrderFrame};
use crate::money::Paise;
use crate::orders::is_working_status;
use crate::orders::tags::is_app_tag;
use crate::symbols::{IndexHandle, InstrumentIndex};
use crate::types::{
    Action, FundsSegmentView, FundsView, HoldingRow, Mode, OrderRow, PositionRow, TradeRow,
};

use super::BooksSource;

/// LIVE source.
#[derive(Clone)]
pub struct KiteBooks {
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub index: IndexHandle,
}

impl KiteBooks {
    fn auth(&self) -> AppResult<Arc<KiteAuth>> {
        self.session.auth()
    }

    /// Converts a Kite failure, reporting a dead session to the session actor.
    fn fail(&self, auth: &KiteAuth, e: KiteError) -> AppError {
        if e.is_session_dead() {
            self.session.report_token_rejected(auth.generation);
        }
        e.into()
    }
}

impl BooksSource for KiteBooks {
    async fn funds(&self) -> AppResult<FundsView> {
        let auth = self.auth()?;
        let m = self.kite.margins(&auth).await.map_err(|e| self.fail(&auth, e))?;
        Ok(map_funds(&m))
    }

    async fn orders(&self) -> AppResult<Vec<OrderRow>> {
        let auth = self.auth()?;
        let rows = self.kite.orders(&auth).await.map_err(|e| self.fail(&auth, e))?;
        let index = self.index.load();
        Ok(rows.iter().map(|o| map_order(o, &index)).collect())
    }

    async fn trades(&self) -> AppResult<Vec<TradeRow>> {
        let auth = self.auth()?;
        let rows = self.kite.trades(&auth).await.map_err(|e| self.fail(&auth, e))?;
        let index = self.index.load();
        Ok(rows.iter().map(|t| map_trade(t, &index)).collect())
    }

    async fn positions(&self) -> AppResult<Vec<PositionRow>> {
        let auth = self.auth()?;
        let p = self.kite.positions(&auth).await.map_err(|e| self.fail(&auth, e))?;
        let index = self.index.load();
        Ok(p.net.iter().map(|r| map_position(r, &index)).collect())
    }

    async fn holdings(&self) -> AppResult<Vec<HoldingRow>> {
        let auth = self.auth()?;
        let rows = self.kite.holdings(&auth).await.map_err(|e| self.fail(&auth, e))?;
        let index = self.index.load();
        Ok(rows.iter().map(|h| map_holding(h, &index)).collect())
    }
}

/// OpenAlgo identity of a Kite `(exchange, tradingsymbol)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedSymbol {
    pub symbol: String,
    pub exchange: String,
    pub mapped: bool,
    pub token: Option<u32>,
}

/// Maps a Kite instrument back to OpenAlgo. Unmapped rows keep Kite's values.
pub fn map_symbol(index: &InstrumentIndex, brexchange: &str, brsymbol: &str) -> MappedSymbol {
    match index.by_broker(brexchange, brsymbol) {
        Some(r) => MappedSymbol { symbol: r.symbol.clone(), exchange: r.exchange.clone(), mapped: true, token: Some(r.token) },
        None => MappedSymbol { symbol: brsymbol.to_string(), exchange: brexchange.to_string(), mapped: false, token: None },
    }
}

fn token_from_json(v: &Option<serde_json::Value>) -> Option<u32> {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_u64().and_then(|x| u32::try_from(x).ok()),
        Some(serde_json::Value::String(s)) => s.parse().ok(),
        _ => None,
    }
}

fn segment_view(s: &KiteSegmentMargins) -> FundsSegmentView {
    FundsSegmentView {
        available_margin_paise: s.net,
        available_cash_paise: s.available.live_balance,
        opening_balance_paise: s.available.opening_balance,
        collateral_paise: s.available.collateral,
        debits_paise: s.utilised.debits,
        span_paise: s.utilised.span,
        exposure_paise: s.utilised.exposure,
        option_premium_paise: s.utilised.option_premium,
        m2m_realised_paise: s.utilised.m2m_realised,
        m2m_unrealised_paise: s.utilised.m2m_unrealised,
    }
}

/// `GET /user/margins` to `FundsView` (equity and commodity).
pub fn map_funds(m: &KiteMargins) -> FundsView {
    FundsView { equity: m.equity.as_ref().map(segment_view), commodity: m.commodity.as_ref().map(segment_view), paper: None }
}

/// Price fields that are 0 because they do not apply are shown as missing.
fn price_for(order_type: &str, price: Option<Paise>) -> Option<Paise> {
    match order_type {
        "MARKET" | "SL-M" => price.filter(|p| *p != 0),
        _ => price,
    }
}

fn trigger_for(order_type: &str, trigger: Option<Paise>) -> Option<Paise> {
    match order_type {
        "SL" | "SL-M" => trigger,
        _ => trigger.filter(|p| *p != 0),
    }
}

fn action_of(s: &str) -> Action {
    Action::parse(s).unwrap_or(Action::Buy)
}

pub fn map_order(o: &KiteOrder, index: &InstrumentIndex) -> OrderRow {
    let m = map_symbol(index, &o.exchange, &o.tradingsymbol);
    OrderRow {
        order_id: o.order_id.clone(),
        exchange_order_id: o.exchange_order_id.clone().filter(|s| !s.is_empty()),
        tag: o.tag.clone().filter(|s| !s.is_empty()),
        app_order: o.tag.as_deref().is_some_and(is_app_tag),
        symbol: m.symbol,
        exchange: m.exchange,
        brsymbol: o.tradingsymbol.clone(),
        brexchange: o.exchange.clone(),
        symbol_mapped: m.mapped,
        token: token_from_json(&o.instrument_token).or(m.token),
        action: action_of(&o.transaction_type),
        quantity: o.quantity,
        filled_quantity: o.filled_quantity,
        pending_quantity: o.pending_quantity,
        cancelled_quantity: o.cancelled_quantity,
        price_type: o.order_type.clone(),
        product: o.product.clone(),
        validity: o.validity.clone(),
        variety: o.variety.clone(),
        price_paise: price_for(&o.order_type, o.price),
        trigger_price_paise: trigger_for(&o.order_type, o.trigger_price),
        average_price_paise: o.average_price.filter(|p| *p != 0),
        status: o.status.clone(),
        status_message: o.status_message.clone().filter(|s| !s.is_empty()),
        order_time_ms: o.order_timestamp.as_deref().and_then(parse_ist_datetime),
        exchange_time_ms: o.exchange_timestamp.as_deref().and_then(parse_ist_datetime),
        modify_count: None,
        working: is_working_status(&o.status),
    }
}

/// A WebSocket order frame as an orderbook row (folded into the cached LIVE
/// orderbook before the debounced `GET /orders`).
pub fn map_frame(f: &OrderFrame, index: &InstrumentIndex) -> OrderRow {
    let m = map_symbol(index, &f.exchange, &f.tradingsymbol);
    OrderRow {
        order_id: f.order_id.clone(),
        exchange_order_id: f.exchange_order_id.clone().filter(|s| !s.is_empty()),
        tag: f.tag.clone().filter(|s| !s.is_empty()),
        app_order: f.tag.as_deref().is_some_and(is_app_tag),
        symbol: m.symbol,
        exchange: m.exchange,
        brsymbol: f.tradingsymbol.clone(),
        brexchange: f.exchange.clone(),
        symbol_mapped: m.mapped,
        token: f.instrument_token.or(m.token),
        action: action_of(&f.transaction_type),
        quantity: f.quantity,
        filled_quantity: f.filled_quantity,
        pending_quantity: f.pending_quantity,
        cancelled_quantity: f.cancelled_quantity,
        price_type: f.order_type.clone(),
        product: f.product.clone(),
        validity: f.validity.clone(),
        variety: f.variety.clone(),
        price_paise: price_for(&f.order_type, f.price_paise),
        trigger_price_paise: trigger_for(&f.order_type, f.trigger_price_paise),
        average_price_paise: f.average_price_paise.filter(|p| *p != 0),
        status: f.status.clone(),
        status_message: f.status_message.clone().filter(|s| !s.is_empty()),
        order_time_ms: f.order_timestamp.as_deref().and_then(parse_ist_datetime),
        exchange_time_ms: f.exchange_timestamp.as_deref().and_then(parse_ist_datetime),
        modify_count: None,
        working: is_working_status(&f.status),
    }
}

pub fn map_trade(t: &KiteTrade, index: &InstrumentIndex) -> TradeRow {
    let m = map_symbol(index, &t.exchange, &t.tradingsymbol);
    TradeRow {
        trade_id: t.trade_id.clone(),
        order_id: t.order_id.clone(),
        exchange_order_id: t.exchange_order_id.clone().filter(|s| !s.is_empty()),
        symbol: m.symbol,
        exchange: m.exchange,
        brsymbol: t.tradingsymbol.clone(),
        brexchange: t.exchange.clone(),
        symbol_mapped: m.mapped,
        action: action_of(&t.transaction_type),
        quantity: t.filled_quantity(),
        price_paise: t.average_price,
        product: t.product.clone(),
        // Never the time-only `order_timestamp`.
        filled_at_ms: t
            .fill_timestamp
            .as_deref()
            .and_then(parse_ist_datetime)
            .or_else(|| t.exchange_timestamp.as_deref().and_then(parse_ist_datetime)),
    }
}

/// Stable position key `mode:exchange:symbol:product`.
pub fn position_key(mode: Mode, exchange: &str, symbol: &str, product: &str) -> String {
    format!("{}:{exchange}:{symbol}:{product}", mode.as_str())
}

pub fn map_position(p: &KitePosition, index: &InstrumentIndex) -> PositionRow {
    let m = map_symbol(index, &p.exchange, &p.tradingsymbol);
    PositionRow {
        key: position_key(Mode::Live, &m.exchange, &m.symbol, &p.product),
        symbol: m.symbol,
        exchange: m.exchange,
        brsymbol: p.tradingsymbol.clone(),
        brexchange: p.exchange.clone(),
        symbol_mapped: m.mapped,
        token: p.instrument_token.or(m.token),
        product: p.product.clone(),
        net_qty: p.quantity,
        overnight_qty: p.overnight_quantity,
        multiplier: p.multiplier,
        buy_qty: p.buy_quantity,
        sell_qty: p.sell_quantity,
        buy_value_paise: p.buy_value.unwrap_or(0),
        sell_value_paise: p.sell_value.unwrap_or(0),
        buy_avg_paise: p.buy_price.filter(|_| p.buy_quantity != 0),
        sell_avg_paise: p.sell_price.filter(|_| p.sell_quantity != 0),
        avg_price_paise: p.average_price.filter(|_| p.quantity != 0),
        ltp_paise: p.last_price.filter(|x| *x > 0),
        pnl_paise: p.pnl,
        realised_paise: p.realised,
        unrealised_paise: p.unrealised,
        multiplier_missing: false,
    }
}

pub fn map_holding(h: &KiteHolding, index: &InstrumentIndex) -> HoldingRow {
    let m = map_symbol(index, &h.exchange, &h.tradingsymbol);
    HoldingRow {
        symbol: m.symbol,
        exchange: m.exchange,
        brsymbol: h.tradingsymbol.clone(),
        brexchange: h.exchange.clone(),
        symbol_mapped: m.mapped,
        token: h.instrument_token.or(m.token),
        isin: h.isin.clone().filter(|s| !s.is_empty()),
        // Total held: settled + T1 + pledged (matches Kite's pnl).
        quantity: h.quantity + h.t1_quantity + h.collateral_quantity,
        t1_quantity: h.t1_quantity,
        average_price_paise: h.average_price.unwrap_or(0),
        ltp_paise: h.last_price.filter(|x| *x > 0),
        close_paise: h.close_price.filter(|x| *x > 0),
        pnl_paise: h.pnl,
        day_change_paise: h.day_change,
        day_change_pct: h.day_change_percentage,
    }
}

/// Re-maps rows that were unmapped when fetched (the master contract was not
/// loaded yet). Returns true when anything changed.
pub fn remap_orders(rows: &mut [OrderRow], index: &InstrumentIndex) -> bool {
    let mut changed = false;
    for r in rows.iter_mut().filter(|r| !r.symbol_mapped) {
        let m = map_symbol(index, &r.brexchange, &r.brsymbol);
        if m.mapped {
            r.symbol = m.symbol;
            r.exchange = m.exchange;
            r.symbol_mapped = true;
            r.token = r.token.or(m.token);
            changed = true;
        }
    }
    changed
}

pub fn remap_trades(rows: &mut [TradeRow], index: &InstrumentIndex) -> bool {
    let mut changed = false;
    for r in rows.iter_mut().filter(|r| !r.symbol_mapped) {
        let m = map_symbol(index, &r.brexchange, &r.brsymbol);
        if m.mapped {
            r.symbol = m.symbol;
            r.exchange = m.exchange;
            r.symbol_mapped = true;
            changed = true;
        }
    }
    changed
}

pub fn remap_positions(rows: &mut [PositionRow], index: &InstrumentIndex) -> bool {
    let mut changed = false;
    for r in rows.iter_mut().filter(|r| !r.symbol_mapped) {
        let m = map_symbol(index, &r.brexchange, &r.brsymbol);
        if m.mapped {
            r.key = position_key(Mode::Live, &m.exchange, &m.symbol, &r.product);
            r.symbol = m.symbol;
            r.exchange = m.exchange;
            r.symbol_mapped = true;
            r.token = r.token.or(m.token);
            changed = true;
        }
    }
    changed
}

pub fn remap_holdings(rows: &mut [HoldingRow], index: &InstrumentIndex) -> bool {
    let mut changed = false;
    for r in rows.iter_mut().filter(|r| !r.symbol_mapped) {
        let m = map_symbol(index, &r.brexchange, &r.brsymbol);
        if m.mapped {
            r.symbol = m.symbol;
            r.exchange = m.exchange;
            r.symbol_mapped = true;
            r.token = r.token.or(m.token);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::transform::{transform, IndexMap, KiteInstrumentRow};

    fn index() -> InstrumentIndex {
        let row = KiteInstrumentRow {
            instrument_token: "147523591".into(),
            exchange_token: "576264".into(),
            tradingsymbol: "CRUDEOIL26DECFUT".into(),
            name: "CRUDEOIL".into(),
            last_price: "0".into(),
            expiry: "2026-12-18".into(),
            strike: "0".into(),
            tick_size: "1".into(),
            lot_size: "1".into(),
            instrument_type: "FUT".into(),
            segment: "MCX-FUT".into(),
            exchange: "MCX".into(),
        };
        InstrumentIndex::build(vec![transform(&row, &IndexMap::default()).unwrap()], 1)
    }

    #[test]
    fn orders_map_back_to_openalgo_or_fall_back() {
        let idx = index();
        let o: KiteOrder = serde_json::from_value(serde_json::json!({
            "order_id": "151220000000000", "status": "OPEN", "tradingsymbol": "CRUDEOIL26DECFUT",
            "exchange": "MCX", "instrument_token": 147523591, "transaction_type": "BUY",
            "order_type": "LIMIT", "product": "NRML", "price": 5000, "trigger_price": 0,
            "average_price": 0, "quantity": 1, "pending_quantity": 1, "filled_quantity": 0,
            "cancelled_quantity": 0, "tag": "RAMT0000000A", "order_timestamp": "2026-12-10 10:00:00"
        }))
        .unwrap();
        let r = map_order(&o, &idx);
        assert_eq!(r.symbol, "CRUDEOIL18DEC26FUT");
        assert!(r.symbol_mapped && r.app_order && r.working);
        assert_eq!(r.price_paise, Some(500_000));
        assert_eq!(r.trigger_price_paise, None);
        assert_eq!(r.average_price_paise, None);
        assert_eq!(r.order_time_ms, Some(crate::clock::ist_ms(2026, 12, 10, 10, 0, 0)));

        let mut o2 = o.clone();
        o2.tradingsymbol = "SOMETHINGELSE".into();
        o2.tag = None;
        let r2 = map_order(&o2, &idx);
        assert_eq!(r2.symbol, "SOMETHINGELSE");
        assert!(!r2.symbol_mapped && !r2.app_order);
    }

    #[test]
    fn positions_and_holdings_map() {
        let idx = index();
        let p: KitePosition = serde_json::from_value(serde_json::json!({
            "tradingsymbol": "CRUDEOIL26DECFUT", "exchange": "MCX", "instrument_token": 147523591,
            "product": "NRML", "quantity": 1, "overnight_quantity": 0, "multiplier": 100,
            "average_price": 5123, "last_price": 5130, "pnl": 700, "realised": 0, "unrealised": 700,
            "buy_quantity": 1, "buy_price": 5123, "buy_value": 512300, "sell_quantity": 0, "sell_price": 0,
            "sell_value": 0
        }))
        .unwrap();
        let r = map_position(&p, &idx);
        assert_eq!(r.key, "live:MCX:CRUDEOIL18DEC26FUT:NRML");
        assert_eq!(r.buy_value_paise, 51_230_000);
        assert_eq!(r.sell_avg_paise, None);
        assert_eq!(r.pnl_paise, Some(70_000));

        let h: KiteHolding = serde_json::from_value(serde_json::json!({
            "tradingsymbol": "SBIN", "exchange": "NSE", "instrument_token": 779521, "isin": "INE062A01020",
            "quantity": 5, "t1_quantity": 2, "collateral_quantity": 1, "average_price": 500.5,
            "last_price": 600, "close_price": 590, "pnl": 795.0
        }))
        .unwrap();
        let hr = map_holding(&h, &idx);
        assert_eq!(hr.quantity, 8);
        assert!(!hr.symbol_mapped);
        assert_eq!(hr.symbol, "SBIN");
        assert_eq!(hr.average_price_paise, 50_050);
    }

    #[test]
    fn funds_map_both_segments() {
        let m: KiteMargins = serde_json::from_value(serde_json::json!({
            "equity": { "enabled": true, "net": 99725.05,
                "available": { "live_balance": 99725.05, "opening_balance": 245431.6, "collateral": 0 },
                "utilised": { "debits": 145706.55, "span": 0, "m2m_realised": 761.7 } },
            "commodity": { "enabled": true, "net": 100661.7, "available": { "live_balance": 100661.7 }, "utilised": {} }
        }))
        .unwrap();
        let f = map_funds(&m);
        let eq = f.equity.unwrap();
        assert_eq!(eq.available_margin_paise, Some(9_972_505));
        assert_eq!(eq.available_cash_paise, Some(9_972_505));
        assert_eq!(eq.m2m_realised_paise, Some(76_170));
        assert_eq!(eq.exposure_paise, None);
        assert_eq!(f.commodity.unwrap().available_margin_paise, Some(10_066_170));
    }

    #[test]
    fn remap_fills_in_later() {
        let empty = InstrumentIndex::empty();
        let o: KiteOrder = serde_json::from_value(serde_json::json!({
            "order_id": "1", "status": "COMPLETE", "tradingsymbol": "CRUDEOIL26DECFUT", "exchange": "MCX",
            "transaction_type": "SELL", "order_type": "MARKET", "product": "NRML", "quantity": 1
        }))
        .unwrap();
        let mut rows = vec![map_order(&o, &empty)];
        assert!(!rows[0].symbol_mapped);
        assert!(remap_orders(&mut rows, &index()));
        assert_eq!(rows[0].symbol, "CRUDEOIL18DEC26FUT");
        assert_eq!(rows[0].token, Some(147523591));
        assert_eq!(rows[0].action, Action::Sell);
    }
}
