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

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

use arc_swap::ArcSwap;
use rusqlite::{params, Connection, OptionalExtension};

use crate::clock::{format_date, ist_date, ist_date_time_ms, parse_date, Clock, SharedClock};
use crate::db::settings::keys;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{ActivationOrigin, AppEvent, EventBus};
use crate::symbols::index::{IndexHandle, InstrumentIndex};
use crate::symbols::search;
use crate::symbols::transform::{
    counts_by_exchange, transform_rows, IndexMap, InstrumentRecord, KiteInstrumentRow, SkipReason, TransformOutput,
};
use crate::types::{
    ExchangeCount, Freshness, InstrumentRef, InstrumentsState, InstrumentsStatus, LoadPhase, LoadProgress, Severity,
    SkipCount, Started, SymbolRow,
};

use super::session::SessionHandle;
use super::KiteClient;

/// Minimum rows for a dump to be accepted.
pub const MIN_ROWS: usize = 50_000;

/// Hour and minute (IST) after which a new dump is expected each day.
pub const FRESHNESS_CUTOFF_IST: (u32, u32) = (8, 30);

/// Minimum spacing of progress updates (at most 4 per second).
pub const PROGRESS_MIN_INTERVAL_MS: i64 = 250;

/// Dashboard default: MCX CRUDEOIL, nearest future.
pub const DASHBOARD_EXCHANGE: &str = "MCX";
pub const DASHBOARD_UNDERLYING: &str = "CRUDEOIL";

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
    if body.len() < 2 || body[0] != 0x1f || body[1] != 0x8b {
        return Ok(body);
    }
    let mut out = Vec::with_capacity(body.len() * 6);
    flate2::read::MultiGzDecoder::new(&body[..]).read_to_end(&mut out).map_err(|e| {
        AppError::internal("The master contract download is a broken gzip file. Download it again.")
            .with_detail(e.to_string())
    })?;
    Ok(out)
}

/// Columns the dump must have.
const REQUIRED_HEADERS: [&str; 5] = ["instrument_token", "tradingsymbol", "exchange", "segment", "instrument_type"];

/// Parses the CSV dump by trimmed header names. Never panics.
pub fn parse_dump(bytes: &[u8]) -> AppResult<ParsedDump> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let mut rdr = csv::ReaderBuilder::new().trim(csv::Trim::All).flexible(true).from_reader(bytes);
    let headers = rdr
        .headers()
        .map_err(|e| {
            AppError::internal("The master contract is not a readable CSV file. Download it again.")
                .with_detail(e.to_string())
        })?
        .clone();
    for h in REQUIRED_HEADERS {
        if !headers.iter().any(|x| x == h) {
            return Err(AppError::internal("The master contract file has an unexpected format. Download it again.")
                .with_detail(format!("missing column {h}")));
        }
    }
    let mut out = ParsedDump::default();
    let mut record = csv::StringRecord::new();
    loop {
        match rdr.read_record(&mut record) {
            Ok(true) => match record.deserialize::<KiteInstrumentRow>(Some(&headers)) {
                Ok(row) => out.rows.push(row),
                Err(_) => out.malformed += 1,
            },
            Ok(false) => break,
            Err(e) => {
                // An IO or UTF-8 error inside one record: count it and go on
                // unless the reader cannot advance any more.
                out.malformed += 1;
                if matches!(e.kind(), csv::ErrorKind::Io(_)) {
                    break;
                }
            }
        }
    }
    Ok(out)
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

/// Inserts the `instrument_loads` row with status `running` and returns its id.
/// A crash leaves it `running`; startup repair marks it failed.
pub fn begin_load(conn: &Connection, origin: LoadOrigin, started_at_ms: i64) -> AppResult<i64> {
    conn.execute(
        "INSERT INTO instrument_loads (origin, status, started_at_ms) VALUES (?1, 'running', ?2)",
        params![origin.as_str(), started_at_ms],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Marks a load failed. The `instruments` table is left untouched.
pub fn fail_load(conn: &Connection, load_id: i64, error: &str, finished_at_ms: i64, bytes: Option<u64>) -> AppResult<()> {
    conn.execute(
        "UPDATE instrument_loads SET status = 'failed', finished_at_ms = ?2, error = ?3, bytes = COALESCE(?4, bytes)
         WHERE id = ?1",
        params![load_id, finished_at_ms, error, bytes.map(|b| b as i64)],
    )?;
    Ok(())
}

fn skipped_json(skipped: &[(SkipReason, u64)]) -> String {
    let m: BTreeMap<&str, u64> = skipped.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    serde_json::to_string(&m).unwrap_or_else(|_| "{}".into())
}

fn counts_json(counts: &[(String, u64)]) -> String {
    let m: BTreeMap<&str, u64> = counts.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    serde_json::to_string(&m).unwrap_or_else(|_| "{}".into())
}

const INSERT_COLUMNS: &str = "symbol, exchange, brsymbol, brexchange, token, exchange_token, name, expiry, \
     strike_paise, strike_text, instrument_type, segment, lot_size, tick_size, tick_size_paise, tradable";

/// Imports transformed records through the staging table with the sanity
/// check, replacing `instruments` in one transaction and recording the load
/// (`load_id` from [`begin_load`]). Runs on the writer connection
/// (`Db::with_writer`) or a test connection. On failure the load row is marked
/// failed and the previous table stays.
pub fn import_records(
    conn: &mut Connection,
    load_id: i64,
    out: &TransformOutput,
    bytes: u64,
    started_at_ms: i64,
    clock: &dyn Clock,
) -> AppResult<ImportReport> {
    import_records_checked(conn, load_id, out, bytes, started_at_ms, clock, MIN_ROWS)
}

/// [`import_records`] with an explicit minimum row count (tests use small fixtures).
pub fn import_records_checked(
    conn: &mut Connection,
    load_id: i64,
    out: &TransformOutput,
    bytes: u64,
    started_at_ms: i64,
    clock: &dyn Clock,
    min_rows: usize,
) -> AppResult<ImportReport> {
    let result = stage_and_swap(conn, load_id, out, bytes, started_at_ms, clock, min_rows);
    if let Err(e) = &result {
        let msg = match &e.detail {
            Some(d) => format!("{} {d}", e.message),
            None => e.message.clone(),
        };
        let _ = conn.execute("DELETE FROM instruments_staging", []);
        let _ = fail_load(conn, load_id, &msg, clock.now_utc_ms(), Some(bytes));
    }
    result
}

fn stage_and_swap(
    conn: &mut Connection,
    load_id: i64,
    out: &TransformOutput,
    bytes: u64,
    started_at_ms: i64,
    clock: &dyn Clock,
    min_rows: usize,
) -> AppResult<ImportReport> {
    // 1. Staging.
    {
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM instruments_staging", [])?;
        {
            let mut stmt = tx.prepare(&format!(
                "INSERT INTO instruments_staging ({INSERT_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
            ))?;
            for r in &out.records {
                stmt.execute(params![
                    r.symbol,
                    r.exchange,
                    r.brsymbol,
                    r.brexchange,
                    r.token as i64,
                    r.exchange_token,
                    r.name,
                    r.expiry.map(format_date),
                    r.strike_paise,
                    r.strike_text,
                    r.instrument_type,
                    r.segment,
                    r.lot_size,
                    r.tick_size,
                    r.tick_size_paise,
                    r.tradable as i64,
                ])?;
            }
        }
        tx.commit()?;
    }

    // 2. Sanity check on the staged rows.
    let (rows, mcx_fut, nfo_opt): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(exchange = 'MCX' AND instrument_type = 'FUT'), 0),
                COALESCE(SUM(exchange = 'NFO' AND instrument_type IN ('CE', 'PE')), 0)
         FROM instruments_staging",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if (rows as usize) < min_rows {
        return Err(AppError::internal("The master contract looks incomplete, so the previous one was kept.")
            .with_detail(format!("{rows} usable rows, at least {min_rows} expected.")));
    }
    if mcx_fut == 0 || nfo_opt == 0 {
        return Err(AppError::internal("The master contract looks incomplete, so the previous one was kept.")
            .with_detail(format!("MCX futures: {mcx_fut}, NFO options: {nfo_opt}.")));
    }

    // 3. Swap in one transaction and record the load.
    let counts = counts_by_exchange(&out.records);
    let skipped = out.skipped_vec();
    let finished = clock.now_utc_ms();
    {
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM instruments", [])?;
        tx.execute(
            &format!("INSERT INTO instruments ({INSERT_COLUMNS}) SELECT {INSERT_COLUMNS} FROM instruments_staging ORDER BY id"),
            [],
        )?;
        tx.execute(
            "UPDATE instrument_loads SET status = 'success', finished_at_ms = ?2, rows_total = ?3, rows_imported = ?4,
               rows_skipped = ?5, skipped_json = ?6, counts_json = ?7, bytes = ?8, error = NULL
             WHERE id = ?1",
            params![
                load_id,
                finished,
                out.rows_total as i64,
                rows,
                out.skipped_total() as i64,
                skipped_json(&skipped),
                counts_json(&counts),
                bytes as i64
            ],
        )?;
        tx.commit()?;
    }
    conn.execute("DELETE FROM instruments_staging", [])?;

    Ok(ImportReport {
        rows_total: out.rows_total,
        rows_imported: rows as u64,
        skipped,
        counts_by_exchange: counts,
        load_id,
        duration_ms: finished - started_at_ms,
    })
}

/// Loads every row of the `instruments` table (startup index build).
pub fn load_all(conn: &Connection) -> AppResult<Vec<InstrumentRecord>> {
    let mut stmt = conn.prepare(&format!("SELECT {INSERT_COLUMNS} FROM instruments ORDER BY id"))?;
    let rows = stmt.query_map([], |r| {
        let expiry: Option<String> = r.get(7)?;
        let token: i64 = r.get(4)?;
        Ok(InstrumentRecord {
            symbol: r.get(0)?,
            exchange: r.get(1)?,
            brsymbol: r.get(2)?,
            brexchange: r.get(3)?,
            token: u32::try_from(token).unwrap_or(0),
            exchange_token: r.get(5)?,
            name: r.get(6)?,
            expiry: expiry.as_deref().and_then(parse_date),
            strike_paise: r.get(8)?,
            strike_text: r.get(9)?,
            instrument_type: r.get(10)?,
            segment: r.get(11)?,
            lot_size: r.get(12)?,
            tick_size: r.get(13)?,
            tick_size_paise: r.get(14)?,
            tradable: r.get::<_, i64>(15)? != 0,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Reads the `index_map` table.
pub fn load_index_map(conn: &Connection) -> AppResult<IndexMap> {
    let mut stmt = conn.prepare("SELECT exchange, kite_symbol, symbol FROM index_map")?;
    let rows = stmt.query_map([], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2)?)))?;
    let mut map = IndexMap::default();
    for row in rows {
        let (k, v) = row?;
        map.map.insert(k, v);
    }
    Ok(map)
}

/// Reads `contract_multipliers` as `(exchange, underlying) -> multiplier`.
pub fn load_multipliers(conn: &Connection) -> AppResult<std::collections::HashMap<(String, String), i64>> {
    let mut stmt = conn.prepare("SELECT exchange, underlying, multiplier FROM contract_multipliers")?;
    let rows = stmt.query_map([], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, i64>(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Contract multiplier for paper P&L (spec section 5): MCX from the table
/// (unknown underlyings give `(1, true)`, "multiplier not set"); other
/// exchanges 1.
pub fn contract_multiplier(conn: &Connection, exchange: &str, underlying: Option<&str>) -> AppResult<(i64, bool)> {
    if exchange != "MCX" {
        return Ok((1, false));
    }
    let Some(u) = underlying else { return Ok((1, true)) };
    let m: Option<i64> = conn
        .query_row(
            "SELECT multiplier FROM contract_multipliers WHERE exchange = 'MCX' AND underlying = ?1",
            [u],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match m {
        Some(v) if v > 0 => (v, false),
        _ => (1, true),
    })
}

/// The last successful load, for the status at startup.
#[derive(Debug, Clone, Default)]
struct LastLoad {
    finished_at_ms: i64,
    duration_ms: i64,
    counts: Vec<ExchangeCount>,
    skipped: Vec<SkipCount>,
}

fn parse_count_map(json: Option<String>) -> Vec<(String, u64)> {
    json.and_then(|j| serde_json::from_str::<BTreeMap<String, u64>>(&j).ok())
        .map(|m| m.into_iter().collect())
        .unwrap_or_default()
}

fn last_success(conn: &Connection) -> AppResult<Option<LastLoad>> {
    Ok(conn
        .query_row(
            "SELECT started_at_ms, finished_at_ms, rows_imported, counts_json, skipped_json FROM instrument_loads
             WHERE status = 'success' ORDER BY id DESC LIMIT 1",
            [],
            |r| {
                let started: i64 = r.get(0)?;
                let finished: Option<i64> = r.get(1)?;
                let rows: Option<i64> = r.get(2)?;
                let counts: Option<String> = r.get(3)?;
                let skipped: Option<String> = r.get(4)?;
                Ok((started, finished, rows, counts, skipped))
            },
        )
        .optional()?
        .map(|(started, finished, _rows, counts, skipped)| {
            let finished = finished.unwrap_or(started);
            LastLoad {
                finished_at_ms: finished,
                duration_ms: finished - started,
                counts: parse_count_map(counts)
                    .into_iter()
                    .map(|(exchange, count)| ExchangeCount { exchange, count })
                    .collect(),
                skipped: parse_count_map(skipped).into_iter().map(|(reason, count)| SkipCount { reason, count }).collect(),
            }
        }))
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
    running: AtomicBool,
    generation: AtomicU64,
    last_progress_ms: AtomicI64,
}

/// Clears the single-flight flag when a load ends, however it ends.
struct RunningGuard(Arc<Inner>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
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
                running: AtomicBool::new(false),
                generation: AtomicU64::new(0),
                last_progress_ms: AtomicI64::new(0),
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

    /// True while a load is running.
    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    fn set_status(&self, status: InstrumentsStatus) {
        self.inner.status.store(Arc::new(status));
        self.inner.deps.bus.publish_global(AppEvent::InstrumentsStatusChanged(self.status()));
    }

    fn update_status(&self, f: impl FnOnce(&mut InstrumentsStatus)) {
        let mut s = self.inner.status.load().as_ref().clone();
        f(&mut s);
        self.set_status(s);
    }

    fn set_progress(&self, phase: LoadPhase, bytes: Option<u64>, rows: Option<u64>) {
        self.update_status(|s| {
            s.state = InstrumentsState::Running;
            s.progress = Some(LoadProgress { phase, bytes, rows });
        });
    }

    /// Swaps in a new index and publishes `InstrumentsLoaded`.
    fn install_index(&self, records: Vec<InstrumentRecord>) -> u64 {
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let rows = records.len() as u64;
        let index = InstrumentIndex::build(records, generation);
        self.inner.index.store(Arc::new(index));
        self.inner.deps.bus.publish_global(AppEvent::InstrumentsLoaded { generation, rows });
        generation
    }

    /// Startup: builds the index from the existing `instruments` table and the
    /// last successful `instrument_loads` row, then publishes `InstrumentsLoaded`
    /// when rows exist.
    pub async fn load_from_db(&self) -> AppResult<()> {
        let (last, records) = self.inner.deps.db.read(|c| Ok((last_success(c)?, load_all(c)?))).await?;
        if records.is_empty() {
            self.set_status(InstrumentsStatus { state: InstrumentsState::Never, ..Default::default() });
            return Ok(());
        }
        let rows = records.len() as u64;
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.install_index(records)).await?;
        let last = last.unwrap_or_default();
        self.set_status(InstrumentsStatus {
            state: InstrumentsState::Ready,
            freshness: Freshness::Never,
            last_success_at_ms: (last.finished_at_ms > 0).then_some(last.finished_at_ms),
            last_duration_ms: (last.finished_at_ms > 0).then_some(last.duration_ms),
            rows: Some(rows),
            counts_by_exchange: last.counts,
            skipped: last.skipped,
            progress: None,
            error: None,
        });
        tracing::info!(rows, "instrument index built from the database");
        Ok(())
    }

    /// Starts a load in the background. `force` ignores freshness.
    /// Returns `busy` when a load is already running.
    pub async fn download(&self, origin: LoadOrigin, force: bool) -> AppResult<Started> {
        if !force && self.status().freshness == Freshness::Fresh && !self.index().is_empty() {
            tracing::info!(origin = origin.as_str(), "master contract is fresh, no download needed");
            return Ok(Started::YES);
        }
        let auth = self.inner.deps.session.auth()?;
        if self.inner.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err(AppError::busy("A download is already running."));
        }
        let guard = RunningGuard(self.inner.clone());
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            let _guard = guard;
            this.run_load(origin, auth).await;
        });
        Ok(Started::YES)
    }

    async fn run_load(&self, origin: LoadOrigin, auth: Arc<super::KiteAuth>) {
        let deps = &self.inner.deps;
        let started = deps.clock.now_utc_ms();
        tracing::info!(origin = origin.as_str(), "master contract download started");
        self.update_status(|s| {
            s.state = InstrumentsState::Running;
            s.error = None;
            s.progress = Some(LoadProgress { phase: LoadPhase::Downloading, bytes: Some(0), rows: None });
        });
        let load_id = match deps.db.write(move |tx| begin_load(tx, origin, started)).await {
            Ok(id) => id,
            Err(e) => return self.fail(None, e, None).await,
        };

        // 1. Download, progress conflated to at most 4 per second.
        let this = self.clone();
        let clock = deps.clock.clone();
        let on_progress = move |bytes: u64| {
            let now = clock.now_utc_ms();
            let last = this.inner.last_progress_ms.load(Ordering::Relaxed);
            if now - last >= PROGRESS_MIN_INTERVAL_MS
                && this.inner.last_progress_ms.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
            {
                this.set_progress(LoadPhase::Downloading, Some(bytes), None);
            }
        };
        let body = match deps.kite.instruments_dump(&auth, &on_progress).await {
            Ok(b) => b,
            Err(e) => {
                if e.is_session_dead() {
                    deps.session.report_token_rejected(auth.generation);
                }
                return self.fail(Some(load_id), e.into(), None).await;
            }
        };
        let bytes = body.len() as u64;
        self.set_progress(LoadPhase::Parsing, Some(bytes), None);

        // 2 to 4. Decompress, parse, transform off the async threads.
        let index_map = match deps.db.read(load_index_map).await {
            Ok(m) => m,
            Err(e) => return self.fail(Some(load_id), e, Some(bytes)).await,
        };
        let transformed = tokio::task::spawn_blocking(move || -> AppResult<TransformOutput> {
            let raw = maybe_gunzip(body)?;
            let parsed = parse_dump(&raw)?;
            drop(raw);
            Ok(transform_rows(&parsed.rows, &index_map, parsed.malformed))
        })
        .await
        .map_err(AppError::from)
        .and_then(|r| r);
        let out = match transformed {
            Ok(o) => Arc::new(o),
            Err(e) => return self.fail(Some(load_id), e, Some(bytes)).await,
        };
        self.set_progress(LoadPhase::Saving, Some(bytes), Some(out.records.len() as u64));

        // 5. Import on the writer connection.
        let out2 = out.clone();
        let clock = deps.clock.clone();
        let report = deps
            .db
            .with_writer(move |conn| import_records(conn, load_id, &out2, bytes, started, clock.as_ref()))
            .await;
        let report = match report {
            Ok(r) => r,
            Err(e) => {
                // import_records already marked the load failed.
                return self.fail(None, e, Some(bytes)).await;
            }
        };
        self.set_progress(LoadPhase::Indexing, Some(bytes), Some(report.rows_imported));

        // 6. Index.
        let records = match Arc::try_unwrap(out) {
            Ok(o) => o.records,
            Err(shared) => shared.records.clone(),
        };
        let this = self.clone();
        let generation = match tokio::task::spawn_blocking(move || this.install_index(records)).await {
            Ok(g) => g,
            Err(e) => return self.fail(None, e.into(), Some(bytes)).await,
        };
        let finished = deps.clock.now_utc_ms();
        self.set_status(InstrumentsStatus {
            state: InstrumentsState::Ready,
            freshness: Freshness::Never,
            last_success_at_ms: Some(finished),
            last_duration_ms: Some(finished - started),
            rows: Some(report.rows_imported),
            counts_by_exchange: report
                .counts_by_exchange
                .iter()
                .map(|(e, c)| ExchangeCount { exchange: e.clone(), count: *c })
                .collect(),
            skipped: report.skipped.iter().map(|(r, c)| SkipCount { reason: r.as_str().to_string(), count: *c }).collect(),
            progress: None,
            error: None,
        });
        tracing::info!(
            origin = origin.as_str(),
            rows = report.rows_imported,
            skipped = report.skipped.iter().map(|(_, c)| c).sum::<u64>(),
            bytes,
            ms = finished - started,
            generation,
            "master contract loaded"
        );
    }

    /// Records a failed load: marks the load row (when given), publishes a
    /// `failed` status (journaled) and, when an index from an earlier load is
    /// still in use, a `ready` status with the error text right after it.
    async fn fail(&self, load_id: Option<i64>, err: AppError, bytes: Option<u64>) {
        let deps = &self.inner.deps;
        let text = match &err.detail {
            Some(d) => format!("{} {d}", err.message),
            None => err.message.clone(),
        };
        tracing::warn!(error = %text, "master contract load failed");
        if let Some(id) = load_id {
            let now = deps.clock.now_utc_ms();
            let t = text.clone();
            if let Err(e) = deps.db.write(move |tx| fail_load(tx, id, &t, now, bytes)).await {
                tracing::warn!(error = %e, "could not record the failed load");
            }
        }
        self.update_status(|s| {
            s.state = InstrumentsState::Failed;
            s.progress = None;
            s.error = Some(text.clone());
        });
        if !self.index().is_empty() {
            self.update_status(|s| {
                s.state = InstrumentsState::Ready;
                s.error = Some(format!("The last download failed; the previous master contract stays in use. {text}"));
            });
        }
        deps.bus.alert(None, Severity::Warning, "The master contract download failed.", Some(text));
    }

    /// Starts the listener for `SessionActivated` (download after an
    /// interactive login, or on reuse when not fresh).
    pub fn spawn_listener(&self) -> tauri::async_runtime::JoinHandle<()> {
        let mut inbox = self.inner.deps.bus.inbox("instruments", crate::events::filters::instruments);
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(env) = inbox.recv().await {
                if let AppEvent::SessionActivated { origin, .. } = &env.event {
                    let (load_origin, force) = match origin {
                        ActivationOrigin::Login => (LoadOrigin::Login, true),
                        ActivationOrigin::Reuse => (LoadOrigin::Reuse, false),
                    };
                    match this.download(load_origin, force).await {
                        Ok(_) => {}
                        Err(e) if e.kind == crate::error::ErrorKind::Busy => {
                            tracing::info!("master contract download already running")
                        }
                        Err(e) => tracing::warn!(error = %e, "master contract download did not start"),
                    }
                }
            }
        })
    }

    /// Resolves `(symbol, exchange)` to an instrument row.
    pub fn resolve(&self, r: &InstrumentRef) -> AppResult<InstrumentRecord> {
        let index = self.index();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        index.get(r.exchange.trim(), r.symbol.trim()).cloned().ok_or_else(|| {
            AppError::not_found(format!(
                "{} on {} is not in the master contract. Search for the symbol and pick it from the list.",
                r.symbol, r.exchange
            ))
        })
    }

    /// Ranked search (exact, prefix, substring over symbol, brsymbol, name,
    /// token), optional exchange filter, limit 50 by default.
    pub fn search(&self, query: &str, exchange: Option<&str>, limit: Option<u32>) -> AppResult<Vec<SymbolRow>> {
        let index = self.index();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        let limit = limit.map(|l| l as usize).unwrap_or(search::DEFAULT_LIMIT);
        Ok(search::search(&index, query, exchange, limit))
    }

    /// The dashboard instrument: MCX CRUDEOIL FUT with the nearest expiry on or
    /// after today (IST), unless the user chose another one (settings
    /// `dashboard_instrument`, `EXCHANGE:SYMBOL`) that still exists.
    pub async fn dashboard_instrument(&self) -> AppResult<SymbolRow> {
        let index = self.index();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        if let Ok(Some(saved)) = self.inner.deps.db.get_setting(keys::DASHBOARD_INSTRUMENT).await {
            if let Some((ex, sym)) = saved.split_once(':') {
                if let Some(r) = index.get(ex, sym) {
                    return Ok(r.to_symbol_row());
                }
            }
        }
        let today = self.inner.deps.clock.today_ist();
        resolve_dashboard(&index, today).map(|r| r.to_symbol_row()).ok_or_else(|| {
            AppError::not_found(
                "No current CRUDEOIL future was found in the master contract. Download it again or pick a symbol.",
            )
        })
    }

    /// The default dashboard instrument, ignoring any saved choice.
    pub fn default_dashboard_instrument(&self) -> AppResult<SymbolRow> {
        let index = self.index();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        let today = self.inner.deps.clock.today_ist();
        resolve_dashboard(&index, today).map(|r| r.to_symbol_row()).ok_or_else(|| {
            AppError::not_found(
                "No current CRUDEOIL future was found in the master contract. Download it again or pick a symbol.",
            )
        })
    }

    /// Saves the user's dashboard choice (settings `dashboard_instrument`,
    /// `EXCHANGE:SYMBOL`). `None` clears it, so the default CRUDEOIL future is
    /// used again. Returns the instrument the dashboard now shows.
    pub async fn set_dashboard_instrument(&self, item: Option<InstrumentRef>) -> AppResult<SymbolRow> {
        match item {
            Some(r) => {
                let rec = self.resolve(&r)?;
                let value = format!("{}:{}", rec.exchange, rec.symbol);
                let now = self.inner.deps.clock.now_utc_ms();
                self.inner.deps.db.set_setting(keys::DASHBOARD_INSTRUMENT, value, now).await?;
                Ok(rec.to_symbol_row())
            }
            None => {
                self.inner
                    .deps
                    .db
                    .write(|tx| crate::db::settings::delete(tx, keys::DASHBOARD_INSTRUMENT))
                    .await?;
                self.dashboard_instrument().await
            }
        }
    }
}

/// Default dashboard instrument for a date: the nearest MCX CRUDEOIL future
/// expiring on or after `today`.
pub fn resolve_dashboard(index: &InstrumentIndex, today: chrono::NaiveDate) -> Option<&InstrumentRecord> {
    index.nearest_future(DASHBOARD_EXCHANGE, DASHBOARD_UNDERLYING, today)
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
        // Shortly after midnight IST the previous evening's load is from the previous day.
        let early = ist_ms(2026, 12, 11, 0, 30, 0);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 21, 0, 0)), early), Freshness::PreviousDay);
        // A load at 07:00 IST stays "before cutoff" for the rest of the day.
        let evening = ist_ms(2026, 12, 10, 22, 0, 0);
        assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 7, 0, 0)), evening), Freshness::BeforeCutoffToday);
    }

    #[test]
    fn gzip_is_sniffed() {
        use std::io::Write;
        let plain = b"instrument_token,tradingsymbol\n1,A\n".to_vec();
        assert_eq!(maybe_gunzip(plain.clone()).unwrap(), plain);
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&plain).unwrap();
        let gz = enc.finish().unwrap();
        assert_eq!(&gz[..2], &[0x1f, 0x8b]);
        assert_eq!(maybe_gunzip(gz).unwrap(), plain);
        assert!(maybe_gunzip(vec![0x1f, 0x8b, 0, 1, 2]).is_err());
    }

    #[test]
    fn parse_counts_malformed_and_reads_shuffled_headers() {
        let csv = "exchange , tradingsymbol,instrument_token,segment,instrument_type,name,expiry,strike,tick_size,lot_size,exchange_token,last_price\n\
                   NSE,SBIN,779521,NSE,EQ,STATE BANK OF INDIA,,0,0.05,1,3045,0\n\
                   NSE,\"BROKEN\n";
        let p = parse_dump(csv.as_bytes()).unwrap();
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].exchange, "NSE");
        assert_eq!(p.rows[0].instrument_token, "779521");
        assert_eq!(p.malformed, 1);
        assert!(parse_dump(b"a,b,c\n1,2,3\n").is_err());
        assert!(parse_dump(b"").is_err());
    }
}
