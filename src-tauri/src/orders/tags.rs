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
    const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    // 36^8 values fit in 8 characters; the counter wraps after that.
    let mut n = counter % 36u64.pow(8);
    let mut buf = [b'0'; 8];
    for slot in buf.iter_mut().rev() {
        *slot = DIGITS[(n % 36) as usize];
        n /= 36;
    }
    format!("{TAG_PREFIX}{}", std::str::from_utf8(&buf).unwrap_or("00000000"))
}

/// True when a Kite tag was produced by this app.
pub fn is_app_tag(tag: &str) -> bool {
    tag.len() == TAG_PREFIX.len() + 8 && tag.starts_with(TAG_PREFIX)
}

/// Increments the counter inside the caller's transaction and returns the tag.
pub fn next_tag(conn: &Connection) -> AppResult<String> {
    conn.execute("INSERT OR IGNORE INTO order_counters (name, value) VALUES (?1, 0)", [COUNTER_NAME])?;
    let value: i64 = conn
        .query_row("UPDATE order_counters SET value = value + 1 WHERE name = ?1 RETURNING value", [COUNTER_NAME], |r| {
            r.get(0)
        })
        .map_err(|e| AppError::internal("Could not create an order tag.").with_detail(e.to_string()))?;
    Ok(format_tag(value.max(0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_base36_and_twelve_chars() {
        assert_eq!(format_tag(0), "AAMT00000000");
        assert_eq!(format_tag(1), "AAMT00000001");
        assert_eq!(format_tag(35), "AAMT0000000Z");
        assert_eq!(format_tag(36), "AAMT00000010");
        assert_eq!(format_tag(36u64.pow(8) - 1), "AAMTZZZZZZZZ");
        assert_eq!(format_tag(36u64.pow(8)), "AAMT00000000");
        let t = format_tag(123_456_789);
        assert_eq!(t.len(), 12);
        assert!(t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
        assert!(is_app_tag(&t));
        assert!(!is_app_tag("connect test order1"));
    }

    #[test]
    fn counter_persists() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn, 0).unwrap();
        assert_eq!(next_tag(&conn).unwrap(), "AAMT00000001");
        assert_eq!(next_tag(&conn).unwrap(), "AAMT00000002");
        let v: i64 = conn.query_row("SELECT value FROM order_counters WHERE name = ?1", [COUNTER_NAME], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
    }
}
