//! LIVE order outcomes and the `app_orders` table (owner: AGENT KITE). Spec section 8.
//!
//! - Intent row first: an `app_orders` row with outcome `intent` is written
//!   before the HTTP call.
//! - Outcome: `accepted` (order id), `rejected` (Kite error_type and message),
//!   `notSent` (connect error), `unknown` (timeout after send, 5xx, unreadable
//!   body). Never resend.

use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, AppResult};
use crate::kite::KiteError;
use crate::types::{Mode, OrderRequest, PlaceOutcome};

/// Delay of the single follow-up `GET /orders` after an `unknown` outcome.
pub const UNKNOWN_FOLLOWUP_DELAY: Duration = Duration::from_secs(2);

/// Outcome word stored before the HTTP call.
pub const INTENT: &str = "intent";

/// Outcome for a failed Kite order call.
pub fn classify_failure(err: &KiteError) -> PlaceOutcome {
    match err {
        // Definite refusals: Kite answered and did not take the order.
        KiteError::Rejected { .. } | KiteError::SessionDead { .. } | KiteError::RateLimited { .. } => {
            PlaceOutcome::Rejected
        }
        KiteError::NotSent { .. } => PlaceOutcome::NotSent,
        // Sent, result not known (a Transient here comes from a read path; for
        // an order write the client already turns it into Unknown).
        KiteError::Unknown { .. } | KiteError::Transient { .. } => PlaceOutcome::Unknown,
    }
}

/// Which operation a sentence is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderVerb {
    Place,
    Modify,
    Cancel,
}

impl OrderVerb {
    fn noun(self) -> &'static str {
        match self {
            OrderVerb::Place => "order",
            OrderVerb::Modify => "modification",
            OrderVerb::Cancel => "cancellation",
        }
    }
}

/// Fixed user sentence for an outcome (cause and next action); Kite's own text
/// goes in the detail.
pub fn outcome_sentence(outcome: PlaceOutcome, err: Option<&KiteError>) -> String {
    verb_sentence(OrderVerb::Place, outcome, err)
}

/// [`outcome_sentence`] for place, modify or cancel.
pub fn verb_sentence(verb: OrderVerb, outcome: PlaceOutcome, err: Option<&KiteError>) -> String {
    let noun = verb.noun();
    match (outcome, err) {
        (PlaceOutcome::Accepted, _) => match verb {
            OrderVerb::Place => "Kite accepted the order. Its status appears in the Orders page.".into(),
            OrderVerb::Modify => "Kite accepted the modification. The Orders page shows the new values.".into(),
            OrderVerb::Cancel => "Kite accepted the cancellation. The Orders page shows the final status.".into(),
        },
        (PlaceOutcome::Rejected, Some(KiteError::SessionDead { .. })) => {
            format!("Kite refused the {noun} because the session ended. Log in again, then retry.")
        }
        (PlaceOutcome::Rejected, Some(KiteError::RateLimited { .. })) => {
            format!("Kite refused the {noun} because too many requests were sent. Wait a few seconds and retry.")
        }
        (PlaceOutcome::Rejected, Some(KiteError::Rejected { error_type, .. })) if error_type == "MarginException" => {
            format!("Kite rejected the {noun}: not enough funds. Add funds or reduce the quantity.")
        }
        (PlaceOutcome::Rejected, _) => {
            format!("Kite rejected the {noun}. Read Kite's reason, correct the {noun} and try again.")
        }
        (PlaceOutcome::NotSent, _) => {
            format!("The {noun} was not sent because Kite could not be reached. Check the connection and try again.")
        }
        (PlaceOutcome::Unknown, _) => match verb {
            OrderVerb::Place => "Kite did not confirm the order. Check the Orders page before placing it again; \
                                 the app checks the orderbook once more in 2 seconds."
                .into(),
            _ => format!("Kite did not confirm the {noun}. Check the Orders page before trying again."),
        },
    }
}

/// Sentence plus Kite's own text, as shown in `PlaceResult.message`.
pub fn message_with_detail(verb: OrderVerb, outcome: PlaceOutcome, err: Option<&KiteError>) -> String {
    let sentence = verb_sentence(verb, outcome, err);
    match err {
        Some(e) if !e.message().is_empty() => format!("{sentence} Kite says: {}", e.message()),
        _ => sentence,
    }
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
    conn.execute(
        "INSERT INTO app_orders
           (mode, tag, symbol, exchange, brsymbol, brexchange, action, quantity, price_type, product,
            price_paise, trigger_paise, outcome, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
        params![
            mode.as_str(),
            tag,
            req.symbol,
            req.exchange,
            brsymbol,
            brexchange,
            req.action.as_str(),
            req.quantity,
            req.price_type.as_str(),
            req.product.as_str(),
            req.price_paise,
            req.trigger_price_paise,
            INTENT,
            now_ms
        ],
    )?;
    Ok(conn.last_insert_rowid())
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
    let n = conn.execute(
        "UPDATE app_orders SET outcome = ?2, broker_order_id = COALESCE(?3, broker_order_id),
           error_type = ?4, error_message = ?5, updated_at_ms = ?6
         WHERE tag = ?1",
        params![tag, outcome.as_str(), broker_order_id, error_type, error_message, now_ms],
    )?;
    if n == 0 {
        return Err(AppError::not_found(format!("No app order with tag {tag}.")));
    }
    Ok(())
}

/// Current outcome word of an app order (`intent`, `accepted`, ...).
pub fn outcome_of(conn: &Connection, tag: &str) -> AppResult<Option<String>> {
    Ok(conn.query_row("SELECT outcome FROM app_orders WHERE tag = ?1", [tag], |r| r.get(0)).optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Action, PriceType, Product};

    #[test]
    fn failures_classify() {
        let rej = KiteError::Rejected { error_type: "InputException".into(), message: "bad".into() };
        assert_eq!(classify_failure(&rej), PlaceOutcome::Rejected);
        assert_eq!(classify_failure(&KiteError::SessionDead { message: "x".into() }), PlaceOutcome::Rejected);
        assert_eq!(classify_failure(&KiteError::RateLimited { message: "x".into() }), PlaceOutcome::Rejected);
        assert_eq!(classify_failure(&KiteError::NotSent { message: "x".into() }), PlaceOutcome::NotSent);
        assert_eq!(classify_failure(&KiteError::Unknown { message: "x".into() }), PlaceOutcome::Unknown);
        assert_eq!(classify_failure(&KiteError::Transient { message: "x".into() }), PlaceOutcome::Unknown);
        let m = message_with_detail(OrderVerb::Place, PlaceOutcome::Rejected, Some(&rej));
        assert!(m.starts_with("Kite rejected the order."));
        assert!(m.ends_with("Kite says: bad"));
        let margin = KiteError::Rejected { error_type: "MarginException".into(), message: "Insufficient funds".into() };
        assert!(outcome_sentence(PlaceOutcome::Rejected, Some(&margin)).contains("not enough funds"));
    }

    #[test]
    fn intent_then_outcome() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn, 0).unwrap();
        let req = OrderRequest {
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            action: Action::Buy,
            quantity: 1,
            price_type: PriceType::Limit,
            product: Product::Nrml,
            price_paise: Some(500_000),
            trigger_price_paise: None,
        };
        insert_intent(&conn, Mode::Live, "AAMT00000001", &req, "CRUDEOIL26DECFUT", "MCX", 10).unwrap();
        assert_eq!(outcome_of(&conn, "AAMT00000001").unwrap().as_deref(), Some("intent"));
        record_outcome(&conn, "AAMT00000001", PlaceOutcome::Accepted, Some("2512100001"), None, None, 11).unwrap();
        assert_eq!(outcome_of(&conn, "AAMT00000001").unwrap().as_deref(), Some("accepted"));
        assert!(record_outcome(&conn, "NOPE", PlaceOutcome::Accepted, None, None, None, 12).is_err());
        // Tags are unique.
        assert!(insert_intent(&conn, Mode::Live, "AAMT00000001", &req, "X", "MCX", 13).is_err());
    }
}
