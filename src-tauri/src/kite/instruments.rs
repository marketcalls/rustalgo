//! Master contract: download, parse, transform, import (owner: AGENT KITE).
//! Spec section 5.
//!
//! Flow of one load (single flight; a second request gets `busy` "A download is
//! already running"):
//! 1. `GET /instruments` with auth (120 s total, 10 s connect), progress as
//!    `instruments:status` with phase `downloading` (conflated, at most 4 per
//!    second, armed by progress).
//! 2. Decompress when gzip (header or `1F 8B` magic).
//! 3. Parse on `spawn_blocking` with the csv crate by trimmed header names;
//!    count malformed rows; never panic (phase `parsing`).
//! 4. Transform every row with `symbols::transform` (skips counted by reason).
//! 5. Import (phase `saving`): staging table, sanity check (more than 50,000
//!    rows, at least one MCX FUT and one NFO option), then one transaction
//!    replaces `instruments` and records `instrument_loads`. A failed load keeps
//!    the previous table.
//! 6. Rebuild the in-memory `InstrumentIndex` (phase `indexing`), swap it in,
//!    publish `InstrumentsLoaded { generation, rows }`.
//!
//! When: always right after an interactive login; on reuse only when not
//! fresh; on the user's Download now. Never on a timer.

use std::sync::Arc;

use arc_swap::ArcSwap;
use rusqlite::Connection;

use crate::clock::{ist_date, ist_date_time_ms, SharedClock};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::symbols::index::{IndexHandle, InstrumentIndex};
use crate::symbols::transform::{IndexMap, InstrumentRecord, KiteInstrumentRow, SkipReason};
use crate::types::{Freshness, InstrumentRef, InstrumentsStatus, Started, SymbolRow};

use super::session::SessionHandle;
use super::KiteClient;

/// Minimum rows for a dump to be accepted.
pub const MIN_ROWS: usize = 50_000;

/// Hour and minute (IST) after which a new dump is expected each day.
pub const FRESHNESS_CUTOFF_IST: (u32, u32) = (8, 30);

/// Why a load started (stored in `instrument_loads.origin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadOrigin {
    Login,
    Reuse,
    Manual,
    /// Tests and the ignored full-dump integration test.
    Test,
}

impl LoadOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            LoadOrigin::Login => "login",
            LoadOrigin::Reuse => "reuse",
            LoadOrigin::Manual => "manual",
            LoadOrigin::Test => "test",
        }
    }
}

/// Freshness of the master contract: fresh when the last success happened
/// today (IST) at or after 08:30 IST.
pub fn freshness(last_success_ms: Option<i64>, now_ms: i64) -> Freshness {
    let Some(last) = last_success_ms else { return Freshness::Never };
    let today = ist_date(now_ms);
    if ist_date(last) != today {
        return Freshness::PreviousDay;
    }
    let cutoff = ist_date_time_ms(
        today,
        chrono::NaiveTime::from_hms_opt(FRESHNESS_CUTOFF_IST.0, FRESHNESS_CUTOFF_IST.1, 0).expect("valid time"),
    );
    if last >= cutoff {
        Freshness::Fresh
    } else {
        Freshness::BeforeCutoffToday
    }
}

/// Result of parsing a dump.
#[derive(Debug, Default)]
pub struct ParsedDump {
    pub rows: Vec<KiteInstrumentRow>,
    /// Rows the csv crate could not read.
    pub malformed: u64,
}

/// Decompresses a gzip body (detected by the `1F 8B` magic), otherwise returns it as is.
pub fn maybe_gunzip(body: Vec<u8>) -> AppResult<Vec<u8>> {
    let _ = body;
    Err(AppError::not_implemented("gzip detection and decompression"))
}

/// Parses the CSV dump by trimmed header names. Never panics.
pub fn parse_dump(bytes: &[u8]) -> AppResult<ParsedDump> {
    let _ = bytes;
    Err(AppError::not_implemented("instruments CSV parsing"))
}

/// Outcome of a transform plus import.
#[derive(Debug, Default, Clone)]
pub struct ImportReport {
    pub rows_total: u64,
    pub rows_imported: u64,
    pub skipped: Vec<(SkipReason, u64)>,
    pub counts_by_exchange: Vec<(String, u64)>,
    pub load_id: i64,
    pub duration_ms: i64,
}

/// Imports transformed records through the staging table with the sanity
/// check, replacing `instruments` in one transaction and recording the load.
/// Runs on the writer connection (`Db::with_writer`) or a test connection.
pub fn import_records(
    conn: &mut Connection,
    records: &[InstrumentRecord],
    origin: LoadOrigin,
    started_at_ms: i64,
    bytes: u64,
) -> AppResult<ImportReport> {
    let _ = (conn, records, origin, started_at_ms, bytes);
    Err(AppError::not_implemented("instruments import"))
}

/// Loads every row of the `instruments` table (startup index build).
pub fn load_all(conn: &Connection) -> AppResult<Vec<InstrumentRecord>> {
    let _ = conn;
    Err(AppError::not_implemented("instruments table read"))
}

/// Reads the `index_map` table.
pub fn load_index_map(conn: &Connection) -> AppResult<IndexMap> {
    let _ = conn;
    Err(AppError::not_implemented("index_map read"))
}

/// Everything the instrument service needs.
#[derive(Clone)]
pub struct InstrumentDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
}

struct Inner {
    deps: InstrumentDeps,
    index: IndexHandle,
    status: ArcSwap<InstrumentsStatus>,
}

/// Cloneable handle to the master contract service.
#[derive(Clone)]
pub struct InstrumentService {
    inner: Arc<Inner>,
}

impl InstrumentService {
    pub fn new(deps: InstrumentDeps) -> Self {
        Self {
            inner: Arc::new(Inner {
                deps,
                index: Arc::new(ArcSwap::from_pointee(InstrumentIndex::empty())),
                status: ArcSwap::from_pointee(InstrumentsStatus::default()),
            }),
        }
    }

    /// Current in-memory index (cheap snapshot).
    pub fn index(&self) -> Arc<InstrumentIndex> {
        self.inner.index.load_full()
    }

    /// Shared swap cell, for modules that keep reading the latest index.
    pub fn index_handle(&self) -> IndexHandle {
        self.inner.index.clone()
    }

    /// Current status (freshness recomputed against the clock).
    pub fn status(&self) -> InstrumentsStatus {
        let mut s = self.inner.status.load().as_ref().clone();
        s.freshness = freshness(s.last_success_at_ms, self.inner.deps.clock.now_utc_ms());
        s
    }

    /// Startup: builds the index from the existing `instruments` table and the
    /// last successful `instrument_loads` row, then publishes `InstrumentsLoaded`
    /// when rows exist.
    pub async fn load_from_db(&self) -> AppResult<()> {
        Err(AppError::not_implemented("instrument index load at startup"))
    }

    /// Starts a load in the background. `force` ignores freshness.
    /// Returns `busy` when a load is already running.
    pub async fn download(&self, origin: LoadOrigin, force: bool) -> AppResult<Started> {
        let _ = (origin, force);
        Err(AppError::not_implemented("master contract download"))
    }

    /// Starts the listener for `SessionActivated` (download after an
    /// interactive login, or on reuse when not fresh).
    pub fn spawn_listener(&self) -> tauri::async_runtime::JoinHandle<()> {
        let _inbox = self.inner.deps.bus.inbox("instruments", crate::events::filters::instruments);
        tauri::async_runtime::spawn(async move {
            // AGENT KITE: drain `_inbox` and trigger downloads. Until then the
            // inbox is dropped here and removed from the bus on the next publish.
        })
    }

    /// Resolves `(symbol, exchange)` to an instrument row.
    pub fn resolve(&self, r: &InstrumentRef) -> AppResult<InstrumentRecord> {
        let _ = r;
        Err(AppError::not_implemented("instrument resolve"))
    }

    /// Ranked search (exact, prefix, substring over symbol, brsymbol, name,
    /// token), optional exchange filter, limit 50 by default.
    pub fn search(&self, query: &str, exchange: Option<&str>, limit: Option<u32>) -> AppResult<Vec<SymbolRow>> {
        let _ = (query, exchange, limit);
        Err(AppError::not_implemented("symbol search"))
    }

    /// The dashboard instrument: MCX CRUDEOIL FUT with the nearest expiry on or
    /// after today (IST), unless the user chose another one (settings
    /// `dashboard_instrument`).
    pub async fn dashboard_instrument(&self) -> AppResult<SymbolRow> {
        Err(AppError::not_implemented("dashboard instrument"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ist_ms;

    #[test]
    fn freshness_rules() {
        let now = ist_ms(2026, 12, 10, 10, 0, 0);
        assert_eq!(freshness(None, now), Freshness::Never);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 8, 31, 0)), now), Freshness::Fresh);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 8, 30, 0)), now), Freshness::Fresh);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 8, 29, 59)), now), Freshness::BeforeCutoffToday);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 9, 23, 0, 0)), now), Freshness::PreviousDay);
    }
}
