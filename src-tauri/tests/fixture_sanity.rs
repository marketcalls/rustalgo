//! Checks that the real-row fixture reads into `KiteInstrumentRow` by header
//! name and covers the cases the symbol transform tests need (spec section 5).

use rustalgo_lib::symbols::transform::KiteInstrumentRow;

fn fixture_rows() -> Vec<KiteInstrumentRow> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/instruments_sample.csv");
    let mut rdr = csv::ReaderBuilder::new().trim(csv::Trim::All).from_path(path).expect("fixture exists");
    rdr.deserialize().map(|r| r.expect("row reads")).collect()
}

#[test]
fn fixture_covers_required_cases() {
    let rows = fixture_rows();
    assert!(rows.len() >= 40, "expected about 40 rows, got {}", rows.len());

    let has = |sym: &str, exch: &str| rows.iter().any(|r| r.tradingsymbol == sym && r.exchange == exch);
    assert!(has("CRUDEOIL26DECFUT", "MCX"));
    assert!(has("CRUDEOILM26DECFUT", "MCX"));
    assert!(has("NIFTY26D1525950CE", "NFO"));
    assert!(has("NIFTY26DEC26000CE", "NFO"));
    assert!(has("BANKEX26DEC72400CE", "BFO"));
    assert!(has("NIFTY26DECFUT", "NFO"));
    for idx in ["NIFTY 50", "NIFTY BANK"] {
        assert!(has(idx, "NSE"), "{idx}");
    }
    for idx in ["SENSEX", "BANKEX"] {
        assert!(has(idx, "BSE"), "{idx}");
    }
    assert!(rows.iter().any(|r| r.exchange == "MCX" && r.segment == "INDICES"));
    assert!(rows.iter().any(|r| r.exchange == "NSE" && r.segment == "NSE"));
    assert!(rows.iter().any(|r| r.exchange == "BSE" && r.segment == "BSE"));
    assert!(rows.iter().any(|r| r.strike.contains('.') && !r.strike.ends_with(".0") && r.exchange == "NFO"));
    assert!(rows.iter().any(|r| r.exchange == "CDS"));
    assert!(rows.iter().any(|r| r.exchange == "NCO"));
    assert!(rows.iter().any(|r| r.exchange == "GLOBAL"));

    let crude = rows.iter().find(|r| r.tradingsymbol == "CRUDEOIL26DECFUT" && r.exchange == "MCX").unwrap();
    assert_eq!(crude.instrument_token, "147523591");
    assert_eq!(crude.expiry, "2026-12-18");
    assert_eq!(crude.name, "CRUDEOIL");
}
