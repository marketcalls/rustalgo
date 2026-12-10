//! Kite instruments row to OpenAlgo symbol (owner: AGENT KITE). Spec section 5.
//!
//! Rules (Phase 1):
//! - Tradable: `NSE`, `BSE` equity (segment equal to the exchange), `NFO`,
//!   `BFO`, `MCX` (FUT, CE, PE). `CDS`, `BCD`, `NCO` imported with tradable 0.
//! - `segment == INDICES` rows become `NSE_INDEX`, `BSE_INDEX`, `MCX_INDEX`
//!   (tradable 0), names mapped through `index_map`; unmapped keep the Kite
//!   tradingsymbol verbatim.
//! - Other exchanges (GLOBAL, NSEIX, ...) are skipped and counted.
//! - Futures: `<name><DD><MON><YY>FUT`; options `<name><DD><MON><YY><strike><CE|PE>`,
//!   strike text from paise (whole rupees without decimals, otherwise two
//!   decimals with trailing zeros trimmed). Month names from [`MONTHS`].
//! - Equity: Kite tradingsymbol verbatim.
//! - Derivative rows with blank `name` are skipped and counted.
//!
//! Examples: `CRUDEOIL26DECFUT` (expiry 2026-12-18) to `CRUDEOIL18DEC26FUT`;
//! `NIFTY26D1525950CE` (expiry 2026-12-15) to `NIFTY15DEC2625950CE`.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, NaiveDate};
use serde::Deserialize;

use crate::money::{self, Paise};
use crate::types::{InstrumentRef, SymbolRow};

/// Fixed English month table (never a locale formatter).
pub const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/// One raw CSV row of the Kite dump, read by header name. Every field is text;
/// conversion and validation happen in [`transform`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
pub struct KiteInstrumentRow {
    pub instrument_token: String,
    #[serde(default)]
    pub exchange_token: String,
    pub tradingsymbol: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub last_price: String,
    #[serde(default)]
    pub expiry: String,
    #[serde(default)]
    pub strike: String,
    #[serde(default)]
    pub tick_size: String,
    #[serde(default)]
    pub lot_size: String,
    #[serde(default)]
    pub instrument_type: String,
    #[serde(default)]
    pub segment: String,
    pub exchange: String,
}

/// One row of the `instruments` table and of the in-memory index.
#[derive(Debug, Clone, PartialEq)]
pub struct InstrumentRecord {
    /// OpenAlgo symbol.
    pub symbol: String,
    /// OpenAlgo exchange (`NSE`, `NFO`, `MCX`, `NSE_INDEX`, ...).
    pub exchange: String,
    /// Kite tradingsymbol verbatim.
    pub brsymbol: String,
    /// Kite exchange verbatim.
    pub brexchange: String,
    pub token: u32,
    pub exchange_token: Option<i64>,
    /// Underlying for derivatives (Kite `name`), company or index name otherwise.
    pub name: Option<String>,
    pub expiry: Option<NaiveDate>,
    pub strike_paise: Option<Paise>,
    pub strike_text: Option<String>,
    /// `EQ`, `FUT`, `CE`, `PE`, or Kite's value for indices.
    pub instrument_type: String,
    pub segment: String,
    /// Kite lot size as shipped (MCX: 1, quantity counted in lots).
    pub lot_size: i64,
    /// Tick size in rupees as shipped.
    pub tick_size: f64,
    /// Tick in paise when exactly representable.
    pub tick_size_paise: Option<Paise>,
    pub tradable: bool,
}

impl InstrumentRecord {
    pub fn instrument_ref(&self) -> InstrumentRef {
        InstrumentRef { symbol: self.symbol.clone(), exchange: self.exchange.clone() }
    }

    /// True for `*_INDEX` exchanges (quote and stream only, orders refused).
    pub fn is_index(&self) -> bool {
        self.exchange.ends_with("_INDEX")
    }

    /// `EXCHANGE:TRADINGSYMBOL` key for Kite REST quotes.
    pub fn kite_key(&self) -> String {
        format!("{}:{}", self.brexchange, self.brsymbol)
    }

    /// IPC shape.
    pub fn to_symbol_row(&self) -> SymbolRow {
        SymbolRow {
            symbol: self.symbol.clone(),
            exchange: self.exchange.clone(),
            brsymbol: self.brsymbol.clone(),
            brexchange: self.brexchange.clone(),
            token: self.token,
            name: self.name.clone(),
            expiry: self.expiry.map(crate::clock::format_date),
            strike_text: self.strike_text.clone(),
            lot_size: self.lot_size,
            tick_size_paise: self.tick_size_paise,
            instrument_type: self.instrument_type.clone(),
            tradable: self.tradable,
        }
    }
}

/// Why a row was skipped (counted per reason in `instrument_loads.skipped_json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SkipReason {
    /// Exchange not imported in Phase 1 (GLOBAL, NSEIX, ...).
    UnsupportedExchange,
    /// Derivative with a blank `name`.
    BlankDerivativeName,
    /// Derivative with a missing or invalid expiry.
    BadExpiry,
    /// Option with a missing or invalid strike.
    BadStrike,
    /// Token, lot size or tick size not a number.
    BadNumber,
    /// Instrument type not handled on this exchange.
    UnsupportedType,
    /// Same OpenAlgo or Kite identity as an earlier row.
    Duplicate,
    /// The csv crate could not read the row.
    Malformed,
}

impl SkipReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipReason::UnsupportedExchange => "unsupportedExchange",
            SkipReason::BlankDerivativeName => "blankDerivativeName",
            SkipReason::BadExpiry => "badExpiry",
            SkipReason::BadStrike => "badStrike",
            SkipReason::BadNumber => "badNumber",
            SkipReason::UnsupportedType => "unsupportedType",
            SkipReason::Duplicate => "duplicate",
            SkipReason::Malformed => "malformed",
        }
    }
}

/// Index name map from the `index_map` table: `(kite exchange, kite tradingsymbol)`
/// to OpenAlgo symbol.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexMap {
    pub map: HashMap<(String, String), String>,
}

impl IndexMap {
    pub fn get(&self, kite_exchange: &str, kite_symbol: &str) -> Option<&str> {
        self.map.get(&(kite_exchange.to_string(), kite_symbol.to_string())).map(String::as_str)
    }
}

/// Kite exchanges imported in Phase 1.
const IMPORTED_EXCHANGES: [&str; 8] = ["NSE", "BSE", "NFO", "BFO", "MCX", "CDS", "BCD", "NCO"];
/// Exchanges whose derivatives are tradable in Phase 1.
const TRADABLE_DERIVATIVE_EXCHANGES: [&str; 3] = ["NFO", "BFO", "MCX"];
/// Exchanges whose equity rows (segment equal to the exchange) are tradable.
const TRADABLE_EQUITY_EXCHANGES: [&str; 2] = ["NSE", "BSE"];

/// OpenAlgo index exchange for a Kite exchange's `INDICES` rows.
fn index_exchange(kite_exchange: &str) -> Option<&'static str> {
    match kite_exchange {
        "NSE" => Some("NSE_INDEX"),
        "BSE" => Some("BSE_INDEX"),
        "MCX" => Some("MCX_INDEX"),
        _ => None,
    }
}

/// Trims a decimal string to its shortest form ("93.2500" to "93.25",
/// "25950.0" to "25950"). `None` when it is not a plain positive decimal.
fn trimmed_decimal(s: &str) -> Option<String> {
    let s = s.trim();
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let frac = frac.trim_end_matches('0');
    if whole == "0" && frac.is_empty() {
        return None;
    }
    Some(if frac.is_empty() { whole.to_string() } else { format!("{whole}.{frac}") })
}

/// Transforms one row. Pure; never panics.
pub fn transform(row: &KiteInstrumentRow, index_map: &IndexMap) -> Result<InstrumentRecord, SkipReason> {
    let brexchange = row.exchange.trim();
    if !IMPORTED_EXCHANGES.contains(&brexchange) {
        return Err(SkipReason::UnsupportedExchange);
    }
    let brsymbol = row.tradingsymbol.trim();
    if brsymbol.is_empty() {
        return Err(SkipReason::UnsupportedType);
    }
    let segment = row.segment.trim();
    let itype = row.instrument_type.trim();

    let token: u32 = row.instrument_token.trim().parse().map_err(|_| SkipReason::BadNumber)?;
    let exchange_token: Option<i64> = row.exchange_token.trim().parse().ok();
    let lot_size: i64 = match row.lot_size.trim() {
        "" => 0,
        v => v.parse::<i64>().or_else(|_| v.parse::<f64>().map(|f| f as i64)).map_err(|_| SkipReason::BadNumber)?,
    };
    let tick_size: f64 = match row.tick_size.trim() {
        "" => 0.0,
        v => v.parse().map_err(|_| SkipReason::BadNumber)?,
    };
    if !tick_size.is_finite() || tick_size < 0.0 || lot_size < 0 {
        return Err(SkipReason::BadNumber);
    }
    let tick_size_paise = money::parse_rupees_exact(row.tick_size.trim()).filter(|p| *p > 0);
    let name = Some(row.name.trim()).filter(|n| !n.is_empty()).map(str::to_string);

    let base = |symbol: String, exchange: String, tradable: bool| InstrumentRecord {
        symbol,
        exchange,
        brsymbol: brsymbol.to_string(),
        brexchange: brexchange.to_string(),
        token,
        exchange_token,
        name: name.clone(),
        expiry: None,
        strike_paise: None,
        strike_text: None,
        instrument_type: itype.to_string(),
        segment: segment.to_string(),
        lot_size,
        tick_size,
        tick_size_paise,
        tradable,
    };

    // Index rows.
    if segment == "INDICES" {
        let Some(ix) = index_exchange(brexchange) else { return Err(SkipReason::UnsupportedType) };
        let symbol = index_map.get(brexchange, brsymbol).unwrap_or(brsymbol).to_string();
        return Ok(base(symbol, ix.to_string(), false));
    }

    // Derivatives: built from columns, never parsed from the tradingsymbol.
    if matches!(itype, "FUT" | "CE" | "PE") {
        if TRADABLE_EQUITY_EXCHANGES.contains(&brexchange) {
            return Err(SkipReason::UnsupportedType);
        }
        let Some(underlying) = name.as_deref() else { return Err(SkipReason::BlankDerivativeName) };
        let expiry = crate::clock::parse_date(&row.expiry).ok_or(SkipReason::BadExpiry)?;
        let code = expiry_code(expiry);
        let mut tradable = TRADABLE_DERIVATIVE_EXCHANGES.contains(&brexchange);
        let mut rec = if itype == "FUT" {
            base(format!("{underlying}{code}FUT"), brexchange.to_string(), tradable)
        } else {
            let (strike_paise, strike_text) = match money::parse_rupees_exact(&row.strike).filter(|p| *p > 0) {
                Some(p) => (Some(p), money::paise_to_trimmed_string(p)),
                None if !tradable => {
                    // CDS and BCD strikes can have more than two decimals; they are
                    // display-only rows, so keep the decimal text as shipped.
                    (None, trimmed_decimal(&row.strike).ok_or(SkipReason::BadStrike)?)
                }
                None => return Err(SkipReason::BadStrike),
            };
            let mut r = base(format!("{underlying}{code}{strike_text}{itype}"), brexchange.to_string(), tradable);
            r.strike_paise = strike_paise;
            r.strike_text = Some(strike_text);
            r
        };
        rec.expiry = Some(expiry);
        // A tradable row needs a usable lot and tick.
        if tradable && (lot_size <= 0 || tick_size_paise.is_none()) {
            tradable = false;
        }
        rec.tradable = tradable;
        return Ok(rec);
    }

    // Equity-like rows: segment equal to the exchange (NSE, BSE equity; NCO
    // spot rows). Kite tradingsymbol verbatim.
    if segment == brexchange {
        let tradable =
            TRADABLE_EQUITY_EXCHANGES.contains(&brexchange) && lot_size > 0 && tick_size_paise.is_some();
        return Ok(base(brsymbol.to_string(), brexchange.to_string(), tradable));
    }

    Err(SkipReason::UnsupportedType)
}

/// `DDMONYY`, for example 2026-12-18 gives `18DEC26`.
pub fn expiry_code(date: NaiveDate) -> String {
    format!("{:02}{}{:02}", date.day(), MONTHS[date.month0() as usize], date.year().rem_euclid(100))
}

/// Result of transforming a whole dump.
#[derive(Debug, Default, Clone)]
pub struct TransformOutput {
    pub records: Vec<InstrumentRecord>,
    /// Skips per reason (sorted by reason).
    pub skipped: BTreeMap<SkipReason, u64>,
    /// Rows read from the CSV, including skipped and malformed ones.
    pub rows_total: u64,
}

impl TransformOutput {
    pub fn skipped_total(&self) -> u64 {
        self.skipped.values().sum()
    }

    pub fn skipped_vec(&self) -> Vec<(SkipReason, u64)> {
        self.skipped.iter().map(|(k, v)| (*k, *v)).collect()
    }
}

/// Transforms every row, counting skips and dropping duplicates of either
/// identity (`(exchange, symbol)` or `(brexchange, brsymbol)`); the first row wins.
/// `malformed` is the number of rows the CSV reader could not read.
pub fn transform_rows(rows: &[KiteInstrumentRow], index_map: &IndexMap, malformed: u64) -> TransformOutput {
    let mut out = TransformOutput { rows_total: rows.len() as u64 + malformed, ..Default::default() };
    if malformed > 0 {
        out.skipped.insert(SkipReason::Malformed, malformed);
    }
    let mut seen_symbol: HashSet<(String, String)> = HashSet::with_capacity(rows.len());
    let mut seen_broker: HashSet<(String, String)> = HashSet::with_capacity(rows.len());
    out.records.reserve(rows.len());
    for row in rows {
        match transform(row, index_map) {
            Ok(rec) => {
                let k1 = (rec.exchange.clone(), rec.symbol.clone());
                let k2 = (rec.brexchange.clone(), rec.brsymbol.clone());
                if seen_symbol.contains(&k1) || seen_broker.contains(&k2) {
                    *out.skipped.entry(SkipReason::Duplicate).or_default() += 1;
                    continue;
                }
                seen_symbol.insert(k1);
                seen_broker.insert(k2);
                out.records.push(rec);
            }
            Err(reason) => *out.skipped.entry(reason).or_default() += 1,
        }
    }
    out
}

/// Counts per OpenAlgo exchange, sorted by exchange.
pub fn counts_by_exchange(records: &[InstrumentRecord]) -> Vec<(String, u64)> {
    let mut m: BTreeMap<&str, u64> = BTreeMap::new();
    for r in records {
        *m.entry(r.exchange.as_str()).or_default() += 1;
    }
    m.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(token: &str, sym: &str, name: &str, expiry: &str, strike: &str, tick: &str, lot: &str, ty: &str, seg: &str, ex: &str) -> KiteInstrumentRow {
        KiteInstrumentRow {
            instrument_token: token.into(),
            exchange_token: "1".into(),
            tradingsymbol: sym.into(),
            name: name.into(),
            last_price: "0".into(),
            expiry: expiry.into(),
            strike: strike.into(),
            tick_size: tick.into(),
            lot_size: lot.into(),
            instrument_type: ty.into(),
            segment: seg.into(),
            exchange: ex.into(),
        }
    }

    #[test]
    fn expiry_codes() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        assert_eq!(expiry_code(d(2026, 12, 18)), "18DEC26");
        assert_eq!(expiry_code(d(2027, 1, 5)), "05JAN27");
        assert_eq!(expiry_code(d(2030, 9, 30)), "30SEP30");
    }

    #[test]
    fn futures_and_options_from_columns() {
        let m = IndexMap::default();
        let f = transform(&row("1", "CRUDEOIL26DECFUT", "CRUDEOIL", "2026-12-18", "0", "1", "1", "FUT", "MCX-FUT", "MCX"), &m).unwrap();
        assert_eq!((f.symbol.as_str(), f.exchange.as_str()), ("CRUDEOIL18DEC26FUT", "MCX"));
        assert!(f.tradable);
        assert_eq!(f.tick_size_paise, Some(100));
        let o = transform(&row("2", "NIFTY26D1525950CE", "NIFTY", "2026-12-15", "25950", "0.05", "65", "CE", "NFO-OPT", "NFO"), &m).unwrap();
        assert_eq!(o.symbol, "NIFTY15DEC2625950CE");
        assert_eq!(o.strike_paise, Some(2_595_000));
        assert_eq!(o.tick_size_paise, Some(5));
        let fr = transform(&row("3", "X26DEC187.5PE", "ADANIPOWER", "2026-12-29", "187.5", "0.01", "3550", "PE", "NFO-OPT", "NFO"), &m).unwrap();
        assert_eq!(fr.symbol, "ADANIPOWER29DEC26187.5PE");
        assert_eq!(fr.strike_text.as_deref(), Some("187.5"));
    }

    #[test]
    fn skips_are_counted() {
        let m = IndexMap::default();
        let blank = row("1", "X26DECFUT", "", "2026-12-18", "0", "1", "1", "FUT", "NFO-FUT", "NFO");
        assert_eq!(transform(&blank, &m), Err(SkipReason::BlankDerivativeName));
        let global = row("2", "US30", "US 30", "", "0", "0", "0", "EQ", "INDICES", "GLOBAL");
        assert_eq!(transform(&global, &m), Err(SkipReason::UnsupportedExchange));
        let bad_exp = row("3", "X26DECFUT", "X", "18-12-2026", "0", "1", "1", "FUT", "NFO-FUT", "NFO");
        assert_eq!(transform(&bad_exp, &m), Err(SkipReason::BadExpiry));
        let bad_tok = row("x", "SBIN", "SBI", "", "0", "0.05", "1", "EQ", "NSE", "NSE");
        assert_eq!(transform(&bad_tok, &m), Err(SkipReason::BadNumber));
        let bad_strike = row("4", "N26DEC0CE", "N", "2026-12-29", "", "0.05", "65", "CE", "NFO-OPT", "NFO");
        assert_eq!(transform(&bad_strike, &m), Err(SkipReason::BadStrike));
        let out = transform_rows(&[blank, global.clone(), global], &m, 2);
        assert_eq!(out.rows_total, 5);
        assert_eq!(out.skipped.get(&SkipReason::UnsupportedExchange), Some(&2));
        assert_eq!(out.skipped.get(&SkipReason::Malformed), Some(&2));
        assert_eq!(out.skipped_total(), 5);
    }

    #[test]
    fn cds_fractional_strike_keeps_decimal_text() {
        let m = IndexMap::default();
        let r = row("5", "USDINR26D1883.1275CE", "USDINR", "2026-12-18", "83.1275", "0.0025", "1", "CE", "CDS-OPT", "CDS");
        let rec = transform(&r, &m).unwrap();
        assert_eq!(rec.symbol, "USDINR18DEC2683.1275CE");
        assert_eq!(rec.strike_paise, None);
        assert!(!rec.tradable);
        assert_eq!(rec.tick_size_paise, None);
        assert_eq!(trimmed_decimal("25950.0").as_deref(), Some("25950"));
        assert_eq!(trimmed_decimal("0"), None);
    }

    #[test]
    fn duplicates_keep_the_first_row() {
        let m = IndexMap::default();
        let a = row("1", "SBIN", "SBI", "", "0", "0.05", "1", "EQ", "NSE", "NSE");
        let b = row("2", "SBIN", "SBI", "", "0", "0.05", "1", "EQ", "NSE", "NSE");
        let out = transform_rows(&[a, b], &m, 0);
        assert_eq!(out.records.len(), 1);
        assert_eq!(out.records[0].token, 1);
        assert_eq!(out.skipped.get(&SkipReason::Duplicate), Some(&1));
    }
}
