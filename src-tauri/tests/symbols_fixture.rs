//! Symbol transform, index and search on the real-row fixture (spec sections 5
//! and 15).

use std::collections::BTreeMap;

use algo_app_lib::clock::FixedClock;
use algo_app_lib::db;
use algo_app_lib::kite::instruments::{
    begin_load, freshness, import_records_checked, load_all, load_index_map, parse_dump, LoadOrigin,
};
use algo_app_lib::symbols::search::search;
use algo_app_lib::symbols::transform::{transform_rows, IndexMap, SkipReason, TransformOutput};
use algo_app_lib::symbols::InstrumentIndex;
use algo_app_lib::types::Freshness;
use chrono::NaiveDate;
use rusqlite::Connection;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/instruments_sample.csv");

fn seeded_conn() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    db::migrate(&mut conn, 0).unwrap();
    conn
}

fn index_map() -> IndexMap {
    load_index_map(&seeded_conn()).unwrap()
}

fn transformed() -> TransformOutput {
    let bytes = std::fs::read(FIXTURE).unwrap();
    let parsed = parse_dump(&bytes).unwrap();
    transform_rows(&parsed.rows, &index_map(), parsed.malformed)
}

fn find<'a>(out: &'a TransformOutput, exchange: &str, symbol: &str) -> &'a algo_app_lib::symbols::InstrumentRecord {
    out.records
        .iter()
        .find(|r| r.exchange == exchange && r.symbol == symbol)
        .unwrap_or_else(|| panic!("{exchange}:{symbol} missing"))
}

#[test]
fn spec_symbols() {
    let out = transformed();
    let crude = find(&out, "MCX", "CRUDEOIL18DEC26FUT");
    assert_eq!(crude.brsymbol, "CRUDEOIL26DECFUT");
    assert_eq!(crude.token, 147523591);
    assert_eq!(crude.lot_size, 1);
    assert_eq!(crude.tick_size_paise, Some(100));
    assert!(crude.tradable);

    let weekly = find(&out, "NFO", "NIFTY15DEC2625950CE");
    assert_eq!(weekly.brsymbol, "NIFTY26D1525950CE");
    assert_eq!(weekly.strike_paise, Some(2_595_000));
    assert_eq!(weekly.lot_size, 65);
    assert_eq!(weekly.tick_size_paise, Some(5));

    let bankex = find(&out, "BFO", "BANKEX31DEC2672400CE");
    assert_eq!(bankex.brsymbol, "BANKEX26DEC72400CE");

    // Monthly NFO option, future, MCX option, second MCX future.
    find(&out, "NFO", "NIFTY29DEC2626000CE");
    find(&out, "NFO", "NIFTY29DEC26FUT");
    find(&out, "MCX", "CRUDEOIL16DEC265900CE");
    find(&out, "MCX", "CRUDEOILM18DEC26FUT");
    find(&out, "BFO", "SENSEX10DEC2684500CE");
    // NCO keeps its own exchange; same Kite symbol as MCX but a different row.
    let nco = find(&out, "NCO", "CRUDEOIL18DEC26FUT");
    assert!(!nco.tradable);
}

#[test]
fn index_rows() {
    let out = transformed();
    for (exchange, symbol, brsymbol) in [
        ("NSE_INDEX", "NIFTY", "NIFTY 50"),
        ("NSE_INDEX", "BANKNIFTY", "NIFTY BANK"),
        ("NSE_INDEX", "FINNIFTY", "NIFTY FIN SERVICE"),
        ("NSE_INDEX", "MIDCPNIFTY", "NIFTY MID SELECT"),
        ("NSE_INDEX", "NIFTYNXT50", "NIFTY NEXT 50"),
        ("NSE_INDEX", "INDIAVIX", "INDIA VIX"),
        ("NSE_INDEX", "NIFTY IT", "NIFTY IT"),
        ("BSE_INDEX", "SENSEX", "SENSEX"),
        ("BSE_INDEX", "BANKEX", "BANKEX"),
        ("BSE_INDEX", "SENSEX50", "SNSX50"),
        ("MCX_INDEX", "MCXCRUDEX", "MCXCRUDEX"),
    ] {
        let r = find(&out, exchange, symbol);
        assert_eq!(r.brsymbol, brsymbol);
        assert!(!r.tradable, "{symbol} must not be tradable");
        assert!(r.is_index());
    }
}

#[test]
fn fractional_strike_and_equities() {
    let out = transformed();
    let adani = find(&out, "NFO", "ADANIPOWER29DEC26187.5CE");
    assert_eq!(adani.strike_paise, Some(18_750));
    assert_eq!(adani.lot_size, 3550);
    assert_eq!(adani.tick_size_paise, Some(1));
    find(&out, "NFO", "ADANIPOWER29DEC26187.5PE");

    let rel = find(&out, "NSE", "RELIANCE");
    assert!(rel.tradable);
    assert_eq!(rel.tick_size_paise, Some(10));
    assert_eq!(find(&out, "BSE", "RELIANCE").token, 128083204);

    // CDS: kept for display, tick 0.0025 is not whole paise, not tradable.
    let usd = find(&out, "CDS", "USDINR18DEC26FUT");
    assert_eq!(usd.tick_size_paise, None);
    assert!(!usd.tradable);
    let gs = find(&out, "CDS", "633GS203531DEC2693.25CE");
    assert!(!gs.tradable);
}

#[test]
fn skips_are_counted() {
    let out = transformed();
    assert_eq!(out.rows_total, 44);
    assert_eq!(out.skipped.get(&SkipReason::UnsupportedExchange), Some(&3));
    assert_eq!(out.skipped_total(), 3);
    assert_eq!(out.records.len(), 41);
    assert!(!out.records.iter().any(|r| r.brexchange == "GLOBAL" || r.brexchange == "NSEIX"));
}

#[test]
fn index_lookups_and_search() {
    let out = transformed();
    let idx = InstrumentIndex::build(out.records.clone(), 1);
    assert_eq!(idx.len(), 41);
    assert_eq!(idx.get("MCX", "CRUDEOIL18DEC26FUT").unwrap().token, 147523591);
    assert_eq!(idx.by_broker("NFO", "NIFTY26D1525950CE").unwrap().symbol, "NIFTY15DEC2625950CE");
    assert_eq!(idx.by_token(256265).unwrap().symbol, "NIFTY");
    // Shared token between MCX and NCO rows: the tradable MCX row wins.
    assert_eq!(idx.by_token(147523591).unwrap().exchange, "MCX");

    let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    let near = idx.nearest_future("MCX", "CRUDEOIL", today).unwrap();
    assert_eq!(near.symbol, "CRUDEOIL18DEC26FUT");
    let after = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    assert_eq!(idx.nearest_future("MCX", "CRUDEOIL", after).unwrap().symbol, "CRUDEOIL19JAN27FUT");
    let opts = idx.options_for_expiry("NFO", "NIFTY", NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
    assert_eq!(opts.len(), 2);

    let hits = search(&idx, "crudeoil", None, 50);
    assert_eq!(hits[0].symbol, "CRUDEOIL18DEC26FUT");
    let hits = search(&idx, "nifty 26000", Some("NFO"), 50);
    assert!(hits.iter().all(|h| h.exchange == "NFO"));
    assert!(hits.iter().any(|h| h.symbol == "NIFTY29DEC2626000CE"));
    assert!(search(&idx, "", None, 50).is_empty());
    let by_token = search(&idx, "779521", None, 50);
    assert_eq!(by_token[0].symbol, "SBIN");
}

#[test]
fn staged_import_round_trip() {
    let mut conn = seeded_conn();
    let out = transformed();
    let clock = FixedClock::at_ist(2026, 12, 10, 9, 0, 0);
    let load_id = begin_load(&conn, LoadOrigin::Test, 0).unwrap();
    let report = import_records_checked(&mut conn, load_id, &out, 3326, 0, &clock, 1).unwrap();
    assert_eq!(report.rows_imported, 41);
    let counts: BTreeMap<String, u64> = report.counts_by_exchange.into_iter().collect();
    assert_eq!(counts.get("MCX"), Some(&7));
    assert_eq!(counts.get("NSE_INDEX"), Some(&7));
    let loaded = load_all(&conn).unwrap();
    assert_eq!(loaded.len(), 41);
    let status: String =
        conn.query_row("SELECT status FROM instrument_loads WHERE id = ?1", [load_id], |r| r.get(0)).unwrap();
    assert_eq!(status, "success");
    // Staging is empty after the swap.
    let staged: i64 = conn.query_row("SELECT COUNT(*) FROM instruments_staging", [], |r| r.get(0)).unwrap();
    assert_eq!(staged, 0);
}

#[test]
fn freshness_rules() {
    use algo_app_lib::clock::ist_ms;
    let now = ist_ms(2026, 12, 10, 9, 0, 0);
    // Loaded today at or after 08:30 IST: fresh.
    assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 8, 30, 0)), now), Freshness::Fresh);
    // Today before 08:30 IST.
    assert_eq!(freshness(Some(ist_ms(2026, 12, 10, 8, 29, 59)), now), Freshness::BeforeCutoffToday);
    // Yesterday.
    assert_eq!(freshness(Some(ist_ms(2026, 12, 9, 20, 0, 0)), now), Freshness::PreviousDay);
    assert_eq!(freshness(None, now), Freshness::Never);
}
