//! LIVE books from Kite (owner: AGENT KITE). Spec section 7.
//!
//! Maps Kite rows to IPC rows. Symbols are mapped back to OpenAlgo through
//! `(brexchange, brsymbol)`; unmapped rows keep Kite's tradingsymbol with
//! `symbolMapped: false` and are never dropped.

use crate::error::{AppError, AppResult};
use crate::kite::rest::{KiteHolding, KiteMargins, KiteOrder, KitePosition, KiteTrade};
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::symbols::{IndexHandle, InstrumentIndex};
use crate::types::{FundsView, HoldingRow, OrderRow, PositionRow, TradeRow};

use super::BooksSource;

/// LIVE source.
#[derive(Clone)]
pub struct KiteBooks {
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub index: IndexHandle,
}

impl BooksSource for KiteBooks {
    async fn funds(&self) -> AppResult<FundsView> {
        Err(AppError::not_implemented("LIVE funds"))
    }

    async fn orders(&self) -> AppResult<Vec<OrderRow>> {
        Err(AppError::not_implemented("LIVE orders"))
    }

    async fn trades(&self) -> AppResult<Vec<TradeRow>> {
        Err(AppError::not_implemented("LIVE trades"))
    }

    async fn positions(&self) -> AppResult<Vec<PositionRow>> {
        Err(AppError::not_implemented("LIVE positions"))
    }

    async fn holdings(&self) -> AppResult<Vec<HoldingRow>> {
        Err(AppError::not_implemented("LIVE holdings"))
    }
}

/// `GET /user/margins` to `FundsView` (equity and commodity).
pub fn map_funds(m: &KiteMargins) -> FundsView {
    let _ = m;
    todo!("AGENT KITE: margins to FundsView")
}

pub fn map_order(o: &KiteOrder, index: &InstrumentIndex) -> OrderRow {
    let _ = (o, index);
    todo!("AGENT KITE: KiteOrder to OrderRow")
}

pub fn map_trade(t: &KiteTrade, index: &InstrumentIndex) -> TradeRow {
    let _ = (t, index);
    todo!("AGENT KITE: KiteTrade to TradeRow")
}

pub fn map_position(p: &KitePosition, index: &InstrumentIndex) -> PositionRow {
    let _ = (p, index);
    todo!("AGENT KITE: KitePosition to PositionRow")
}

pub fn map_holding(h: &KiteHolding, index: &InstrumentIndex) -> HoldingRow {
    let _ = (h, index);
    todo!("AGENT KITE: KiteHolding to HoldingRow")
}
