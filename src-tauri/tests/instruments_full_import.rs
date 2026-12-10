//! Full master contract import (spec section 5). Ignored by default: run with
//!
//! ```text
//! ALGO_INSTRUMENTS_CSV=/path/to/instruments.csv cargo test --test instruments_full_import -- --ignored --nocapture
//! ```
//!
//! Parses, transforms and imports the whole dump into a temporary SQLite file
//! through the same staging and swap path the app uses, then prints row counts
//! per exchange, skip counts and timings.

use std::time::Instant;

use algo_app_lib::clock::SystemClock;
use algo_app_lib::db;
use algo_app_lib::kite::instruments::{
    begin_load, import_records, load_all, load_index_map, maybe_gunzip, parse_dump, LoadOrigin,
};
use algo_app_lib::symbols::transform::transform_rows;
use algo_app_lib::symbols::InstrumentIndex;
use rusqlite::Connection;

#[test]
#[ignore = "needs ALGO_INSTRUMENTS_CSV pointing at a full Kite instruments dump"]
fn full_dump_import() {
    let path = std::env::var("ALGO_INSTRUMENTS_CSV").expect("set ALGO_INSTRUMENTS_CSV to the dump file");
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("algo.sqlite");
    let mut conn = Connection::open(&db_path).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;").unwrap();
    db::migrate(&mut conn, 0).unwrap();

    let t0 = Instant::now();
    let raw = std::fs::read(&path).unwrap();
    let bytes = raw.len() as u64;
    let body = maybe_gunzip(raw).unwrap();
    let t_read = t0.elapsed();

    let t1 = Instant::now();
    let parsed = parse_dump(&body).unwrap();
    let t_parse = t1.elapsed();

    let t2 = Instant::now();
    let map = load_index_map(&conn).unwrap();
    let out = transform_rows(&parsed.rows, &map, parsed.malformed);
    let t_transform = t2.elapsed();

    let t3 = Instant::now();
    let clock = SystemClock;
    let load_id = begin_load(&conn, LoadOrigin::Test, 0).unwrap();
    let report = import_records(&mut conn, load_id, &out, bytes, 0, &clock).unwrap();
    let t_import = t3.elapsed();

    let t4 = Instant::now();
    let records = load_all(&conn).unwrap();
    let index = InstrumentIndex::build(records, 1);
    let t_index = t4.elapsed();

    println!("dump: {path} ({bytes} bytes)");
    println!("rows in dump: {}", report.rows_total);
    println!("rows imported: {}", report.rows_imported);
    println!("rows by exchange:");
    for (exchange, count) in &report.counts_by_exchange {
        println!("  {exchange:<10} {count:>8}");
    }
    println!("skipped:");
    for (reason, count) in &report.skipped {
        println!("  {:<22} {count:>8}", reason.as_str());
    }
    println!(
        "timings ms: read {} parse {} transform {} import {} reload+index {} total {}",
        t_read.as_millis(),
        t_parse.as_millis(),
        t_transform.as_millis(),
        t_import.as_millis(),
        t_index.as_millis(),
        t0.elapsed().as_millis()
    );

    assert_eq!(index.len() as u64, report.rows_imported);
    assert_eq!(report.rows_imported + report.skipped.iter().map(|(_, c)| c).sum::<u64>(), report.rows_total);
    assert!(index.nearest_future("MCX", "CRUDEOIL", chrono::Utc::now().date_naive()).is_some());
}
