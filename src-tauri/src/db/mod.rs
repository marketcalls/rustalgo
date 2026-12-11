//! SQLite access (spec section 3).
//!
//! - One database file `rustalgo.db` in the Tauri app data dir.
//! - WAL, `foreign_keys=ON`, `busy_timeout=5000`, `synchronous=NORMAL`.
//! - One writer connection owned by a dedicated thread. Callers send a closure
//!   and get the result back through a oneshot reply ([`Db::write`]). Each write
//!   closure runs inside one transaction that commits on `Ok` and rolls back on `Err`.
//! - Read-only connections for queries ([`Db::read`]), run on `spawn_blocking`.
//! - Migrations are embedded and applied in order at open.

pub mod journal;
pub mod settings;
pub mod watchlists;

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::{params, Connection, OpenFlags, Transaction};

use crate::clock::{format_date, SharedClock};
use crate::error::{AppError, AppResult};

/// Database file name inside the app data dir.
pub const DB_FILE: &str = "rustalgo.db";

/// Busy timeout for every connection, in milliseconds.
pub const BUSY_TIMEOUT_MS: u64 = 5000;

/// Maximum idle read connections kept for reuse.
const MAX_IDLE_READERS: usize = 4;

/// Embedded migrations: (version, name, SQL). Append only; never edit an applied one.
const MIGRATIONS: &[(i64, &str, &str)] = &[
    (1, "0001_phase1", include_str!("../../migrations/0001_phase1.sql")),
    (2, "0002_watchlists", include_str!("../../migrations/0002_watchlists.sql")),
];

type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

struct DbInner {
    path: PathBuf,
    writer: std::sync::mpsc::Sender<Job>,
    readers: Mutex<Vec<Connection>>,
}

/// Cloneable database handle.
#[derive(Clone)]
pub struct Db {
    inner: Arc<DbInner>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db").field("path", &self.inner.path).finish()
    }
}

impl Db {
    /// Opens (or creates) the database in `dir`, applies pragmas and migrations,
    /// repairs state left by a crash, and starts the writer thread.
    pub fn open_in_dir(dir: &Path, clock: &SharedClock) -> AppResult<Db> {
        std::fs::create_dir_all(dir)?;
        Self::open(&dir.join(DB_FILE), clock)
    }

    /// Opens (or creates) the database file at `path`. See [`Db::open_in_dir`].
    pub fn open(path: &Path, clock: &SharedClock) -> AppResult<Db> {
        let mut conn = Connection::open(path)?;
        apply_write_pragmas(&conn)?;
        let now_ms = clock.now_utc_ms();
        migrate(&mut conn, now_ms)?;
        startup_repair(&mut conn, now_ms, &format_date(clock.today_ist()))?;

        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("db-writer".into())
            .spawn(move || writer_loop(conn, rx))
            .map_err(|e| AppError::internal("Could not start the database writer.").with_detail(e.to_string()))?;

        Ok(Db { inner: Arc::new(DbInner { path: path.to_path_buf(), writer: tx, readers: Mutex::new(Vec::new()) }) })
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// Runs `f` on the writer thread inside one transaction and returns its result.
    /// Commits on `Ok`, rolls back on `Err`. Never call from the writer thread itself.
    pub async fn write<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> AppResult<T> + Send + 'static,
    {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        self.send_job(Box::new(move |conn| {
            let _ = reply_tx.send(run_in_tx(conn, f));
        }))?;
        reply_rx.await.map_err(|_| writer_gone())?
    }

    /// Blocking variant of [`Db::write`] for `spawn_blocking` contexts and tests.
    /// Must not be called on an async runtime thread.
    pub fn write_blocking<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> AppResult<T> + Send + 'static,
    {
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        self.send_job(Box::new(move |conn| {
            let _ = reply_tx.send(run_in_tx(conn, f));
        }))?;
        reply_rx.recv().map_err(|_| writer_gone())?
    }

    /// Runs `f` with the writer connection itself, without an implicit
    /// transaction. Use only for bulk work that manages its own transactions
    /// (the instruments import). Keep it short: all other writes wait.
    pub async fn with_writer<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        self.send_job(Box::new(move |conn| {
            let _ = reply_tx.send(f(conn));
        }))?;
        reply_rx.await.map_err(|_| writer_gone())?
    }

    /// Runs a read-only query on a pooled read connection on `spawn_blocking`.
    pub async fn read<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> AppResult<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read_blocking(f)).await?
    }

    /// Blocking variant of [`Db::read`].
    pub fn read_blocking<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&Connection) -> AppResult<T>,
    {
        let conn = match self.inner.readers.lock().pop() {
            Some(c) => c,
            None => open_reader(&self.inner.path)?,
        };
        let result = f(&conn);
        let mut pool = self.inner.readers.lock();
        if pool.len() < MAX_IDLE_READERS {
            pool.push(conn);
        }
        result
    }

    fn send_job(&self, job: Job) -> AppResult<()> {
        self.inner.writer.send(job).map_err(|_| writer_gone())
    }
}

fn writer_gone() -> AppError {
    AppError::internal("The database writer stopped. Restart the app.")
}

fn run_in_tx<T>(conn: &mut Connection, f: impl FnOnce(&Transaction<'_>) -> AppResult<T>) -> AppResult<T> {
    let tx = conn.transaction()?;
    match f(&tx) {
        Ok(v) => {
            tx.commit()?;
            Ok(v)
        }
        Err(e) => {
            // Dropping the transaction rolls it back.
            drop(tx);
            Err(e)
        }
    }
}

fn writer_loop(mut conn: Connection, rx: std::sync::mpsc::Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        // A panicking job must not kill the writer; its reply sender is dropped
        // and the caller sees "writer stopped" for that one request.
        if std::panic::catch_unwind(AssertUnwindSafe(|| job(&mut conn))).is_err() {
            tracing::error!("database write job panicked");
            // Make sure no transaction is left open.
            let _ = conn.execute_batch("ROLLBACK");
        }
    }
    tracing::info!("database writer stopped");
}

fn apply_write_pragmas(conn: &Connection) -> AppResult<()> {
    let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        tracing::warn!(mode = %mode, "SQLite did not switch to WAL");
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    Ok(())
}

fn open_reader(path: &Path) -> AppResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

/// Applies every embedded migration not yet recorded in `schema_migrations`.
pub fn migrate(conn: &mut Connection, now_ms: i64) -> AppResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at_ms INTEGER NOT NULL)",
    )?;
    for (version, name, sql) in MIGRATIONS {
        let applied: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
            [version],
            |r| r.get(0),
        )?;
        if applied {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .map_err(|e| AppError::internal(format!("Database migration {name} failed.")).with_detail(e.to_string()))?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at_ms) VALUES (?1, ?2, ?3)",
            params![version, name, now_ms],
        )?;
        tx.commit()?;
        tracing::info!(version, name, "applied migration");
    }
    Ok(())
}

/// Startup repair (spec section 3, startup step 1) and first-run seed rows that
/// need the clock: marks loads left `running` as failed and creates the paper
/// account row on first run.
fn startup_repair(conn: &mut Connection, now_ms: i64, today_ist: &str) -> AppResult<()> {
    let tx = conn.transaction()?;
    let repaired = tx.execute(
        "UPDATE instrument_loads SET status = 'failed', finished_at_ms = ?1,
           error = 'Interrupted: the app closed while the master contract was loading.'
         WHERE status = 'running'",
        [now_ms],
    )?;
    if repaired > 0 {
        tracing::warn!(repaired, "marked interrupted instrument loads as failed");
    }
    ensure_paper_account(&tx, now_ms, today_ist)?;
    let pruned = prune_old_rows(&tx, now_ms - RETENTION_MS)?;
    if pruned > 0 {
        tracing::info!(pruned, "old journal and order frame rows removed");
    }
    tx.commit()?;
    Ok(())
}

/// How long journal rows and recorded order frames are kept.
pub const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Deletes journal rows and recorded WebSocket order frames older than
/// `cutoff_ms` (once at startup, so the database does not grow without limit).
/// Paper ledger, orders and trades are account history and are kept.
pub fn prune_old_rows(conn: &Connection, cutoff_ms: i64) -> AppResult<usize> {
    let journal = conn.execute("DELETE FROM journal WHERE at_ms < ?1", [cutoff_ms])?;
    let frames = conn.execute("DELETE FROM order_frames WHERE received_at_ms < ?1", [cutoff_ms])?;
    Ok(journal + frames)
}

/// Creates the `paper_account` row on first run from `paper_config.capital_paise`.
pub fn ensure_paper_account(conn: &Connection, now_ms: i64, today_ist: &str) -> AppResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO paper_account
           (id, capital_paise, used_margin_paise, realised_total_paise, current_trading_day, account_epoch, updated_at_ms)
         SELECT 1, CAST(value AS INTEGER), 0, 0, ?1, 1, ?2 FROM paper_config WHERE key = 'capital_paise'",
        params![today_ist, now_ms],
    )?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::clock::FixedClock;

    /// Opens a fresh database in a temp dir. Keep the returned dir alive.
    pub fn temp_db() -> (tempfile::TempDir, Db, SharedClock) {
        let dir = tempfile::tempdir().expect("temp dir");
        let clock: SharedClock = Arc::new(FixedClock::at_ist(2026, 12, 10, 9, 0, 0));
        let db = Db::open_in_dir(dir.path(), &clock).expect("open db");
        (dir, db, clock)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::temp_db;
    use super::*;

    #[test]
    fn old_journal_and_frames_are_pruned() {
        let (_dir, db, _clock) = temp_db();
        db.write_blocking(|tx| {
            for at in [1_000, 5_000] {
                tx.execute(
                    "INSERT INTO journal (at_ms, at_ist, kind, severity, source, message) VALUES (?1, 'x', 'k', 'info', 's', 'm')",
                    [at],
                )?;
                tx.execute(
                    "INSERT INTO order_frames (received_at_ms, order_id, status, payload_json) VALUES (?1, '1', 'OPEN', '{}')",
                    [at],
                )?;
            }
            Ok(())
        })
        .unwrap();
        let removed = db.write_blocking(|tx| prune_old_rows(tx, 2_000)).unwrap();
        assert_eq!(removed, 2);
        let left: i64 = db
            .read_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM journal WHERE at_ms < 2000", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn migrates_seeds_and_writes() {
        let (_dir, db, _clock) = temp_db();

        let (maps, mults, cfg, account_day): (i64, i64, i64, String) = db
            .read(|c| {
                Ok((
                    c.query_row("SELECT COUNT(*) FROM index_map", [], |r| r.get(0))?,
                    c.query_row("SELECT multiplier FROM contract_multipliers WHERE underlying = 'CRUDEOIL'", [], |r| {
                        r.get(0)
                    })?,
                    c.query_row("SELECT CAST(value AS INTEGER) FROM paper_config WHERE key = 'capital_paise'", [], |r| {
                        r.get(0)
                    })?,
                    c.query_row("SELECT current_trading_day FROM paper_account WHERE id = 1", [], |r| r.get(0))?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(maps, 9);
        assert_eq!(mults, 100);
        assert_eq!(cfg, 1_000_000_000);
        assert_eq!(account_day, "2026-12-10");

        // A failing write rolls back.
        let err = db
            .write(|tx| {
                tx.execute("INSERT INTO order_counters (name, value) VALUES ('x', 1)", [])?;
                Err::<(), _>(AppError::validation("nope"))
            })
            .await
            .unwrap_err();
        assert_eq!(err.kind, crate::error::ErrorKind::Validation);
        let n: i64 = db
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM order_counters WHERE name = 'x'", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(n, 0);

        // A successful write commits and is visible to readers.
        db.write(|tx| Ok(tx.execute("INSERT INTO order_counters (name, value) VALUES ('x', 1)", [])?))
            .await
            .unwrap();
        let n: i64 = db
            .read(|c| Ok(c.query_row("SELECT value FROM order_counters WHERE name = 'x'", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(n, 1);
    }

    fn applied_versions(c: &Connection) -> Vec<i64> {
        c.prepare("SELECT version FROM schema_migrations ORDER BY version")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn migration_2_applies_on_a_fresh_database() {
        let mut c = Connection::open_in_memory().unwrap();
        migrate(&mut c, 1).unwrap();
        assert_eq!(applied_versions(&c), vec![1, 2]);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM watchlist_items WHERE watchlist_id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        // Running again changes nothing.
        migrate(&mut c, 2).unwrap();
        assert_eq!(applied_versions(&c), vec![1, 2]);
    }

    #[test]
    fn migration_2_applies_on_a_database_with_phase1_data() {
        let mut c = Connection::open_in_memory().unwrap();
        // A 1.0.0 database: only migration 1, with data.
        c.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at_ms INTEGER NOT NULL)",
        )
        .unwrap();
        c.execute_batch(MIGRATIONS[0].2).unwrap();
        c.execute("INSERT INTO schema_migrations (version, name, applied_at_ms) VALUES (1, '0001_phase1', 0)", []).unwrap();
        settings::set(&c, settings::keys::KITE_API_KEY, "abcdefgh12", 5).unwrap();
        settings::set(&c, settings::keys::DASHBOARD_INSTRUMENT, "MCX:CRUDEOIL18DEC26FUT", 5).unwrap();
        migrate(&mut c, 7).unwrap();
        assert_eq!(applied_versions(&c), vec![1, 2]);
        assert_eq!(settings::get(&c, settings::keys::KITE_API_KEY).unwrap().as_deref(), Some("abcdefgh12"));
        assert_eq!(
            settings::get(&c, settings::keys::DASHBOARD_INSTRUMENT).unwrap().as_deref(),
            Some("MCX:CRUDEOIL18DEC26FUT")
        );
        assert_eq!(settings::get(&c, watchlists::SEED_SETTING).unwrap().as_deref(), Some("pending"));
        let lists = watchlists::list(&c).unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].name, "Default");
    }

    #[test]
    fn reopen_is_idempotent_and_repairs_running_loads() {
        let dir = tempfile::tempdir().unwrap();
        let clock: SharedClock = Arc::new(crate::clock::FixedClock::at_ist(2026, 12, 10, 9, 0, 0));
        {
            let db = Db::open_in_dir(dir.path(), &clock).unwrap();
            db.write_blocking(|tx| {
                Ok(tx.execute(
                    "INSERT INTO instrument_loads (origin, status, started_at_ms) VALUES ('login', 'running', 1)",
                    [],
                )?)
            })
            .unwrap();
        }
        let db = Db::open_in_dir(dir.path(), &clock).unwrap();
        let status: String = db
            .read_blocking(|c| Ok(c.query_row("SELECT status FROM instrument_loads", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(status, "failed");
        let accounts: i64 =
            db.read_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM paper_account", [], |r| r.get(0))?)).unwrap();
        assert_eq!(accounts, 1);
    }
}
