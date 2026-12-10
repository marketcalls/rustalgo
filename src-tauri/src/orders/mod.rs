//! Order routing (owner: AGENT KITE). Spec section 8.
//!
//! `OrderRouter` routes by the mode carried in the command; it never reads the
//! global mode. PAPER goes to `PaperHandle`; LIVE goes to Kite through
//! `kite::rest` with an `app_orders` intent row written first (outcome.rs) and
//! a tag from tags.rs.
//!
//! Validation before sending (both modes, [`validate_order`]): instrument
//! exists and is tradable; not an index exchange; quantity is a positive
//! multiple of `lot_size`; prices are positive multiples of the tick; CNC only
//! for NSE or BSE equity; SL limit on the correct side of the trigger.

pub mod outcome;
pub mod tags;

use crate::clock::SharedClock;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::paper::PaperHandle;
use crate::symbols::InstrumentRecord;
use crate::types::{Mode, OrderChanges, OrderRequest, PlaceResult};

/// An order that passed [`validate_order`], with its instrument row copied.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedOrder {
    pub request: OrderRequest,
    pub instrument: InstrumentRecord,
}

/// Section 8 validation shared by LIVE and PAPER.
pub fn validate_order(req: &OrderRequest, instrument: Option<&InstrumentRecord>) -> AppResult<ValidatedOrder> {
    let _ = (req, instrument);
    Err(AppError::not_implemented("order validation"))
}

/// True for statuses that allow Modify and Cancel: OPEN, TRIGGER PENDING and
/// any status ending in PENDING.
pub fn is_working_status(status: &str) -> bool {
    status == "OPEN" || status == "TRIGGER PENDING" || status.ends_with("PENDING")
}

/// Everything the router needs.
#[derive(Clone)]
pub struct OrderDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
    pub paper: PaperHandle,
}

/// Cloneable order router.
#[derive(Clone)]
pub struct OrderRouter {
    deps: OrderDeps,
}

impl OrderRouter {
    pub fn new(deps: OrderDeps) -> Self {
        Self { deps }
    }

    /// Places an order in `mode`.
    pub async fn place(&self, mode: Mode, req: OrderRequest) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.place(req).await,
            Mode::Live => self.place_live(req).await,
        }
    }

    /// Modifies a working order in `mode`.
    pub async fn modify(&self, mode: Mode, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.modify(order_id, changes).await,
            Mode::Live => self.modify_live(order_id, changes).await,
        }
    }

    /// Cancels a working order in `mode`.
    pub async fn cancel(&self, mode: Mode, order_id: String) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.cancel(order_id).await,
            Mode::Live => self.cancel_live(order_id).await,
        }
    }

    /// LIVE place: validate, tag, intent row, `POST /orders/regular` (5 s, never
    /// retried), outcome row, `AppOrderOutcome` event.
    async fn place_live(&self, req: OrderRequest) -> AppResult<PlaceResult> {
        let _ = req;
        Err(AppError::not_implemented("LIVE place_order"))
    }

    /// LIVE modify: `PUT /orders/regular/{order_id}`.
    async fn modify_live(&self, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        let _ = (order_id, changes);
        Err(AppError::not_implemented("LIVE modify_order"))
    }

    /// LIVE cancel: `DELETE /orders/regular/{order_id}`.
    async fn cancel_live(&self, order_id: String) -> AppResult<PlaceResult> {
        let _ = order_id;
        Err(AppError::not_implemented("LIVE cancel_order"))
    }

    /// Starts the follow-up task: on an `unknown` outcome, one `GET /orders`
    /// 2 s later (armed by the outcome event) matched by tag; WebSocket order
    /// frames also resolve it. Never resends.
    pub fn spawn_followups(&self) -> tauri::async_runtime::JoinHandle<()> {
        tauri::async_runtime::spawn(async move {
            // AGENT KITE: lossless inbox with events::filters::orders.
        })
    }

    pub fn deps(&self) -> &OrderDeps {
        &self.deps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_statuses() {
        assert!(is_working_status("OPEN"));
        assert!(is_working_status("TRIGGER PENDING"));
        assert!(is_working_status("MODIFY VALIDATION PENDING"));
        assert!(!is_working_status("COMPLETE"));
        assert!(!is_working_status("CANCELLED"));
        assert!(!is_working_status("REJECTED"));
    }
}
