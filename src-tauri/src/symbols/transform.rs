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

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Deserialize;

use crate::money::Paise;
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

/// Transforms one row. Pure; never panics.
pub fn transform(row: &KiteInstrumentRow, index_map: &IndexMap) -> Result<InstrumentRecord, SkipReason> {
    let _ = (row, index_map);
    todo!("AGENT KITE: Kite row to OpenAlgo symbol")
}

/// `DDMONYY`, for example 2026-12-18 gives `18DEC26`.
pub fn expiry_code(date: NaiveDate) -> String {
    let _ = date;
    todo!("AGENT KITE: expiry code from the fixed month table")
}
