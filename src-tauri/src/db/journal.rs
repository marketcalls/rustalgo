//! Activity journal (spec section 13a): append-only rows in the `journal` table,
//! announced to the UI as `journal:appended` after commit.
//!
//! Two ways to write:
//!
//! - The journal mirror ([`Journal::spawn_mirror`]) turns bus events into rows
//!   (session transitions, instrument loads, feed state, order intents and
//!   outcomes, order frames, mode changes, alerts).
//! - Modules that change state in their own transaction (the paper engine)
//!   call [`insert`] inside that transaction and then [`Journal::announce`]
//!   after commit, so the journal row and the state change commit together.
//!
//! Rows never contain secrets, access tokens or URLs with tokens.

use std::sync::Arc;

use rusqlite::{params, Connection};

use crate::clock::format_ist_datetime;
use crate::error::AppResult;
use crate::events::{filters, AppEvent, Envelope, EventBus, SessionEndReason};
use crate::types::{InstrumentsState, JournalEntry, MdState, Mode, SessionState, Severity};

use super::Db;

/// Largest page returned by `get_journal`.
pub const MAX_PAGE: u32 = 500;

/// A journal row before it is written.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalRecord {
    pub mode: Option<Mode>,
    /// Event kind, for example `ModeChanged` or `PaperFill`.
    pub kind: String,
    pub severity: Severity,
    /// Module that produced it: `session`, `instruments`, `feed`, `orders`, `paper`, `mode`, `app`.
    pub source: String,
    /// One readable sentence.
    pub message: String,
    pub payload: Option<serde_json::Value>,
}

impl JournalRecord {
    pub fn new(
        mode: Option<Mode>,
        kind: impl Into<String>,
        severity: Severity,
        source: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self { mode, kind: kind.into(), severity, source: source.into(), message: message.into(), payload: None }
    }

    pub fn with_payload(mut self, payload: serde_json::Value) -> Self {
        self.payload = Some(payload);
        self
    }
}

/// Inserts a row (inside the caller's transaction or on any write connection)
/// and returns the entry to announce after commit.
pub fn insert(conn: &Connection, at_ms: i64, rec: &JournalRecord) -> AppResult<JournalEntry> {
    let at_ist = format_ist_datetime(at_ms);
    let payload_json = match &rec.payload {
        Some(v) => Some(serde_json::to_string(v)?),
        None => None,
    };
    conn.execute(
        "INSERT INTO journal (at_ms, at_ist, mode, kind, severity, source, message, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            at_ms,
            at_ist,
            rec.mode.map(|m| m.as_str()),
            rec.kind,
            rec.severity.as_str(),
            rec.source,
            rec.message,
            payload_json
        ],
    )?;
    Ok(JournalEntry {
        seq: conn.last_insert_rowid(),
        at_ms,
        at_ist,
        mode: rec.mode,
        kind: rec.kind.clone(),
        severity: rec.severity,
        source: rec.source.clone(),
        message: rec.message.clone(),
        payload: rec.payload.clone(),
    })
}

/// Newest first, `seq < before_seq` when given, at most `limit` (capped at [`MAX_PAGE`]).
pub fn list(conn: &Connection, limit: u32, before_seq: Option<i64>) -> AppResult<Vec<JournalEntry>> {
    let limit = limit.clamp(1, MAX_PAGE);
    let mut stmt = conn.prepare(
        "SELECT seq, at_ms, at_ist, mode, kind, severity, source, message, payload_json
         FROM journal WHERE (?1 IS NULL OR seq < ?1) ORDER BY seq DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![before_seq, limit], |r| {
        let mode: Option<String> = r.get(3)?;
        let severity: String = r.get(5)?;
        let payload: Option<String> = r.get(8)?;
        Ok(JournalEntry {
            seq: r.get(0)?,
            at_ms: r.get(1)?,
            at_ist: r.get(2)?,
            mode: mode.as_deref().and_then(Mode::parse),
            kind: r.get(4)?,
            severity: Severity::parse(&severity).unwrap_or(Severity::Info),
            source: r.get(6)?,
            message: r.get(7)?,
            payload: payload.and_then(|p| serde_json::from_str(&p).ok()),
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// True for events the mirror turns into rows. Paper events are journaled by
/// the paper engine in its own transaction and are excluded here.
pub fn is_journaled(e: &AppEvent) -> bool {
    match e {
        AppEvent::SessionChanged(_)
        | AppEvent::SessionEnded { .. }
        | AppEvent::InstrumentsLoaded { .. }
        | AppEvent::MdStatusChanged(_)
        | AppEvent::OrderFrameReceived(_)
        | AppEvent::OrderFrameUnreadable { .. }
        | AppEvent::ModeChanged { .. }
        | AppEvent::AppOrderIntent { .. }
        | AppEvent::AppOrderOutcome(_)
        | AppEvent::Alert(_) => true,
        AppEvent::InstrumentsStatusChanged(s) => s.state == InstrumentsState::Failed,
        _ => false,
    }
}

/// Maps a bus event to a journal row, or `None` when it is not journaled.
pub fn record_for_event(env: &Envelope) -> Option<JournalRecord> {
    if !is_journaled(&env.event) {
        return None;
    }
    let mode = env.mode;
    let kind = env.kind();
    let rec = match &env.event {
        AppEvent::SessionChanged(s) => {
            let severity = match s.state {
                SessionState::Expired | SessionState::Unverified => Severity::Warning,
                _ => Severity::Info,
            };
            let who = s.user_id.as_deref().map(|u| format!(" ({u})")).unwrap_or_default();
            let mut msg = format!("Session state: {}{who}.", session_word(s.state));
            if let Some(m) = &s.message {
                msg.push(' ');
                msg.push_str(m);
            }
            JournalRecord::new(mode, kind, severity, "session", msg)
        }
        AppEvent::SessionEnded { reason, .. } => {
            let msg = match reason {
                SessionEndReason::Logout => "Logged out of Kite.",
                SessionEndReason::Expired => "The Kite session expired at 06:00 IST.",
                SessionEndReason::TokenRejected => "Kite rejected the access token. Log in again.",
                SessionEndReason::CredentialsChanged => "The API key or secret changed. The session ended.",
            };
            let severity =
                if matches!(reason, SessionEndReason::Logout) { Severity::Info } else { Severity::Warning };
            JournalRecord::new(mode, kind, severity, "session", msg)
        }
        AppEvent::InstrumentsLoaded { rows, generation } => JournalRecord::new(
            mode,
            kind,
            Severity::Info,
            "instruments",
            format!("Master contract loaded: {rows} instruments."),
        )
        .with_payload(serde_json::json!({ "rows": rows, "generation": generation })),
        AppEvent::InstrumentsStatusChanged(s) => JournalRecord::new(
            mode,
            "InstrumentsLoadFailed",
            Severity::Warning,
            "instruments",
            format!(
                "Master contract load failed. {}",
                s.error.as_deref().unwrap_or("The previous instruments stay in use.")
            ),
        ),
        AppEvent::MdStatusChanged(s) => {
            let severity = match s.state {
                MdState::AuthRejected => Severity::Critical,
                MdState::Backoff => Severity::Warning,
                _ => Severity::Info,
            };
            let mut msg = format!("Feed state: {}.", md_word(s.state));
            if s.state == MdState::Backoff {
                msg = format!("Feed state: reconnecting (attempt {}).", s.reconnect_attempt);
            }
            if s.state == MdState::AuthRejected {
                if let Some(m) = &s.message {
                    msg.push(' ');
                    msg.push_str(m);
                }
            }
            JournalRecord::new(mode, kind, severity, "feed", msg)
        }
        AppEvent::OrderFrameReceived(f) => JournalRecord::new(
            Some(Mode::Live),
            kind,
            Severity::Info,
            "orders",
            format!(
                "Order update {}: {} {} {} filled {}/{}.",
                f.order_id,
                f.status,
                f.transaction_type,
                f.tradingsymbol,
                f.filled_quantity,
                f.quantity
            ),
        )
        .with_payload(serde_json::json!({
            "orderId": f.order_id, "status": f.status, "tag": f.tag,
            "exchange": f.exchange, "tradingsymbol": f.tradingsymbol,
        })),
        AppEvent::OrderFrameUnreadable { reason } => JournalRecord::new(
            Some(Mode::Live),
            kind,
            Severity::Warning,
            "orders",
            format!("An order update from Kite could not be read; the orderbook is read again. {reason}"),
        ),
        AppEvent::ModeChanged { from, to } => JournalRecord::new(
            Some(*to),
            kind,
            Severity::Info,
            "mode",
            format!("Mode changed from {} to {}.", from.label(), to.label()),
        ),
        AppEvent::AppOrderIntent { mode: m, tag, request } => JournalRecord::new(
            Some(*m),
            kind,
            Severity::Info,
            "orders",
            format!(
                "{} order intent {tag}: {} {} {} {} {}.",
                m.label(),
                request.action.as_str(),
                request.quantity,
                request.symbol,
                request.exchange,
                request.price_type.as_str()
            ),
        )
        .with_payload(serde_json::to_value(request).unwrap_or_default()),
        AppEvent::AppOrderOutcome(o) => {
            let severity = match o.outcome {
                crate::types::PlaceOutcome::Accepted => Severity::Info,
                crate::types::PlaceOutcome::Unknown => Severity::Critical,
                _ => Severity::Warning,
            };
            let mut msg = format!(
                "{} {:?} {} for {} {}: {}.",
                o.mode.label(),
                o.op,
                o.tag,
                o.symbol,
                o.exchange,
                o.outcome.as_str()
            );
            if let Some(m) = &o.message {
                msg.push(' ');
                msg.push_str(m);
            }
            JournalRecord::new(Some(o.mode), kind, severity, "orders", msg)
                .with_payload(serde_json::to_value(o).unwrap_or_default())
        }
        AppEvent::Alert(a) => {
            let mut msg = a.title.clone();
            if let Some(d) = &a.detail {
                msg.push_str(": ");
                msg.push_str(d);
            }
            JournalRecord::new(mode, kind, a.severity, "app", msg)
        }
        _ => return None,
    };
    Some(rec)
}

fn session_word(s: SessionState) -> &'static str {
    match s {
        SessionState::LoggedOut => "logged out",
        SessionState::LoggingIn => "logging in",
        SessionState::Exchanging => "exchanging the request token",
        SessionState::Unverified => "unverified",
        SessionState::Active => "active",
        SessionState::Expired => "expired",
    }
}

fn md_word(s: MdState) -> &'static str {
    match s {
        MdState::Idle => "off",
        MdState::Connecting => "connecting",
        MdState::Live => "live",
        MdState::Backoff => "reconnecting",
        MdState::AuthRejected => "refused by Kite",
    }
}

/// Cloneable journal handle.
#[derive(Clone)]
pub struct Journal {
    db: Db,
    bus: EventBus,
}

impl Journal {
    pub fn new(db: Db, bus: EventBus) -> Self {
        Self { db, bus }
    }

    /// Writes one row now and publishes `journal:appended` after commit.
    pub async fn append(&self, rec: JournalRecord) -> AppResult<JournalEntry> {
        let at_ms = self.bus.clock().now_utc_ms();
        self.append_at(at_ms, rec).await
    }

    /// Writes one row with an explicit timestamp and publishes it after commit.
    pub async fn append_at(&self, at_ms: i64, rec: JournalRecord) -> AppResult<JournalEntry> {
        let entry = self.db.write(move |tx| insert(tx, at_ms, &rec)).await?;
        self.announce(entry.clone());
        Ok(entry)
    }

    /// Publishes `journal:appended` for a row the caller inserted in its own
    /// transaction. Call only after that transaction committed.
    pub fn announce(&self, entry: JournalEntry) {
        let mode = entry.mode;
        self.bus.publish(mode, AppEvent::JournalAppended(entry));
    }

    /// Newest first page.
    pub async fn list(&self, limit: u32, before_seq: Option<i64>) -> AppResult<Vec<JournalEntry>> {
        self.db.read(move |c| list(c, limit, before_seq)).await
    }

    /// Starts the mirror task: a lossless inbox of journaled kinds, written in
    /// order. A failed write logs an error and continues.
    pub fn spawn_mirror(&self) -> tauri::async_runtime::JoinHandle<()> {
        let mut inbox = self.bus.inbox("journal", filters::journal);
        let journal = self.clone();
        tauri::async_runtime::spawn(async move {
            // `md:status` also changes with the subscription count; only a
            // change of feed state (or reconnect attempt) is journaled. The
            // feed starts idle, which needs no row.
            let mut last_feed: (MdState, u32) = (MdState::Idle, 0);
            while let Some(env) = inbox.recv().await {
                if let AppEvent::MdStatusChanged(s) = &env.event {
                    let now = (s.state, s.reconnect_attempt);
                    if now == last_feed {
                        continue;
                    }
                    last_feed = now;
                }
                if let Some(rec) = record_for_event(&env) {
                    if let Err(e) = journal.append_at(env.at_ms, rec).await {
                        tracing::error!(kind = env.kind(), error = %e, "journal write failed");
                    }
                }
            }
        })
    }
}

/// Shared journal handle.
pub type SharedJournal = Arc<Journal>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::temp_db;

    #[tokio::test]
    async fn append_lists_and_announces() {
        let (_dir, db, clock) = temp_db();
        let bus = EventBus::new(clock);
        let mut rx = bus.subscribe();
        let journal = Journal::new(db, bus.clone());

        let a = journal
            .append(JournalRecord::new(Some(Mode::Paper), "Test", Severity::Info, "app", "first"))
            .await
            .unwrap();
        let b = journal
            .append(
                JournalRecord::new(None, "Test", Severity::Warning, "app", "second")
                    .with_payload(serde_json::json!({ "x": 1 })),
            )
            .await
            .unwrap();
        assert!(b.seq > a.seq);
        assert_eq!(a.at_ist, "2026-12-10 09:00:00");

        let page = journal.list(10, None).await.unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].message, "second");
        assert_eq!(page[0].payload, Some(serde_json::json!({ "x": 1 })));
        assert_eq!(page[1].mode, Some(Mode::Paper));
        let older = journal.list(10, Some(b.seq)).await.unwrap();
        assert_eq!(older.len(), 1);

        let env = rx.recv().await.unwrap();
        assert_eq!(env.kind(), "JournalAppended");
    }

    #[test]
    fn mirror_mapping() {
        let env = Envelope {
            seq: 1,
            at_ms: 0,
            mode: Some(Mode::Paper),
            event: AppEvent::ModeChanged { from: Mode::Live, to: Mode::Paper },
        };
        let rec = record_for_event(&env).unwrap();
        assert_eq!(rec.message, "Mode changed from LIVE to PAPER.");
        let ticks = Envelope { seq: 2, at_ms: 0, mode: None, event: AppEvent::Ticks(vec![]) };
        assert!(record_for_event(&ticks).is_none());
    }
}
