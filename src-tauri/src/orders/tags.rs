//! App order tags (owner: AGENT KITE). Spec section 8.
//!
//! `AAMT` plus an 8 character uppercase base36 counter persisted in
//! `order_counters` (name `app_order_tag`): 12 characters, within Kite's
//! 20 character limit. Tags identify app orders in LIVE books and resolve
//! `unknown` outcomes.

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

pub const TAG_PREFIX: &str = "AAMT";
/// `order_counters.name` of the tag counter.
pub const COUNTER_NAME: &str = "app_order_tag";

/// `AAMT` + counter in base36, zero padded to 8 characters.
pub fn format_tag(counter: u64) -> String {
    let _ = counter;
    todo!("AGENT KITE: base36 tag")
}

/// True when a Kite tag was produced by this app.
pub fn is_app_tag(tag: &str) -> bool {
    tag.len() == TAG_PREFIX.len() + 8 && tag.starts_with(TAG_PREFIX)
}

/// Increments the counter inside the caller's transaction and returns the tag.
pub fn next_tag(conn: &Connection) -> AppResult<String> {
    let _ = conn;
    Err(AppError::not_implemented("order tag counter"))
}
