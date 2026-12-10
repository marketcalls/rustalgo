//! LIVE order outcomes and the `app_orders` table (owner: AGENT KITE). Spec section 8.
//!
//! - Intent row first: an `app_orders` row with outcome `intent` is written
//!   before the HTTP call.
//! - Outcome: `accepted` (order id), `rejected` (Kite error_type and message),
//!   `notSent` (connect error), `unknown` (timeout after send, 5xx, unreadable
//!   body). Never resend.

use std::time::Duration;

use rusqlite::Connection;

use crate::error::{AppError, AppResult};
use crate::kite::KiteError;
use crate::types::{Mode, OrderRequest, PlaceOutcome};

/// Delay of the single follow-up `GET /orders` after an `unknown` outcome.
pub const UNKNOWN_FOLLOWUP_DELAY: Duration = Duration::from_secs(2);

/// Outcome for a failed Kite order call.
pub fn classify_failure(err: &KiteError) -> PlaceOutcome {
    let _ = err;
    todo!("AGENT KITE: KiteError to PlaceOutcome")
}

/// Fixed user sentence for an outcome (cause and next action); Kite's own text
/// goes in the detail.
pub fn outcome_sentence(outcome: PlaceOutcome, err: Option<&KiteError>) -> String {
    let _ = (outcome, err);
    todo!("AGENT KITE: outcome sentences")
}

/// Inserts the intent row (outcome `intent`) and returns its id.
#[allow(clippy::too_many_arguments)]
pub fn insert_intent(
    conn: &Connection,
    mode: Mode,
    tag: &str,
    req: &OrderRequest,
    brsymbol: &str,
    brexchange: &str,
    now_ms: i64,
) -> AppResult<i64> {
    let _ = (conn, mode, tag, req, brsymbol, brexchange, now_ms);
    Err(AppError::not_implemented("app_orders intent row"))
}

/// Records the outcome on the intent row.
pub fn record_outcome(
    conn: &Connection,
    tag: &str,
    outcome: PlaceOutcome,
    broker_order_id: Option<&str>,
    error_type: Option<&str>,
    error_message: Option<&str>,
    now_ms: i64,
) -> AppResult<()> {
    let _ = (conn, tag, outcome, broker_order_id, error_type, error_message, now_ms);
    Err(AppError::not_implemented("app_orders outcome"))
}
