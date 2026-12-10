//! In-memory instrument index (owner: AGENT KITE). Spec section 5.
//!
//! Built once per successful load and swapped in atomically (`ArcSwap`), so
//! readers never lock. Lookups:
//! - `(exchange, symbol)` (OpenAlgo identity),
//! - `(brexchange, brsymbol)` (Kite identity, used to map LIVE books and frames back),
//! - `instrument_token` (multi-valued: tokens can be reused after expiry; the
//!   current load wins),
//! - chains by `(exchange, underlying)` with sorted expiries.

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::NaiveDate;

use super::transform::InstrumentRecord;

/// Shared swap cell holding the current index.
pub type IndexHandle = Arc<ArcSwap<InstrumentIndex>>;

/// Futures and options of one underlying on one exchange.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chain {
    /// Sorted ascending, unique.
    pub expiries: Vec<NaiveDate>,
    /// Indexes into `InstrumentIndex::records`, sorted by expiry.
    pub futures: Vec<usize>,
    /// Indexes into `InstrumentIndex::records`, sorted by expiry, strike, type.
    pub options: Vec<usize>,
}

/// Immutable index over one load.
#[derive(Debug, Default)]
pub struct InstrumentIndex {
    generation: u64,
    records: Vec<InstrumentRecord>,
    by_symbol: HashMap<(String, String), usize>,
    by_broker: HashMap<(String, String), usize>,
    by_token: HashMap<u32, Vec<usize>>,
    chains: HashMap<(String, String), Chain>,
}

impl InstrumentIndex {
    /// An empty index (before the first load).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Builds the index from one load's records.
    pub fn build(records: Vec<InstrumentRecord>, generation: u64) -> Self {
        let n = records.len();
        let mut by_symbol = HashMap::with_capacity(n);
        let mut by_broker = HashMap::with_capacity(n);
        let mut by_token: HashMap<u32, Vec<usize>> = HashMap::with_capacity(n);
        let mut chains: HashMap<(String, String), Chain> = HashMap::new();
        for (i, r) in records.iter().enumerate() {
            // First row wins for both identities (the import already removed duplicates).
            by_symbol.entry((r.exchange.clone(), r.symbol.clone())).or_insert(i);
            by_broker.entry((r.brexchange.clone(), r.brsymbol.clone())).or_insert(i);
            by_token.entry(r.token).or_default().push(i);
            if let (Some(name), Some(_)) = (r.name.as_ref(), r.expiry) {
                if matches!(r.instrument_type.as_str(), "FUT" | "CE" | "PE") {
                    let chain = chains.entry((r.exchange.clone(), name.clone())).or_default();
                    if r.instrument_type == "FUT" {
                        chain.futures.push(i);
                    } else {
                        chain.options.push(i);
                    }
                }
            }
        }
        // Several rows for one token (rare): tradable rows first, then non-index rows.
        for v in by_token.values_mut() {
            if v.len() > 1 {
                v.sort_by_key(|&i| (!records[i].tradable, records[i].is_index(), i));
            }
        }
        for chain in chains.values_mut() {
            chain.futures.sort_by_key(|&i| (records[i].expiry, i));
            chain.options.sort_by(|&a, &b| {
                let (ra, rb) = (&records[a], &records[b]);
                (ra.expiry, ra.strike_paise, &ra.instrument_type, &ra.strike_text)
                    .cmp(&(rb.expiry, rb.strike_paise, &rb.instrument_type, &rb.strike_text))
            });
            let mut expiries: Vec<NaiveDate> =
                chain.futures.iter().chain(chain.options.iter()).filter_map(|&i| records[i].expiry).collect();
            expiries.sort_unstable();
            expiries.dedup();
            chain.expiries = expiries;
        }
        Self { generation, records, by_symbol, by_broker, by_token, chains }
    }

    /// Load generation (increments per successful load).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn records(&self) -> &[InstrumentRecord] {
        &self.records
    }

    /// Lookup by OpenAlgo identity.
    pub fn get(&self, exchange: &str, symbol: &str) -> Option<&InstrumentRecord> {
        self.by_symbol.get(&(exchange.to_string(), symbol.to_string())).map(|&i| &self.records[i])
    }

    /// Lookup by Kite identity (`exchange`, `tradingsymbol` from Kite).
    pub fn by_broker(&self, brexchange: &str, brsymbol: &str) -> Option<&InstrumentRecord> {
        self.by_broker.get(&(brexchange.to_string(), brsymbol.to_string())).map(|&i| &self.records[i])
    }

    /// Lookup by token; the current load wins when a token is reused.
    pub fn by_token(&self, token: u32) -> Option<&InstrumentRecord> {
        self.by_token.get(&token).and_then(|v| v.first()).map(|&i| &self.records[i])
    }

    /// Every row carrying this token.
    pub fn all_by_token(&self, token: u32) -> Vec<&InstrumentRecord> {
        self.by_token.get(&token).map(|v| v.iter().map(|&i| &self.records[i]).collect()).unwrap_or_default()
    }

    /// Chain for an underlying (matched exactly, never by prefix).
    pub fn chain(&self, exchange: &str, underlying: &str) -> Option<&Chain> {
        self.chains.get(&(exchange.to_string(), underlying.to_string()))
    }

    /// Record at a chain position.
    pub fn record(&self, i: usize) -> Option<&InstrumentRecord> {
        self.records.get(i)
    }

    /// Nearest future of an underlying with expiry on or after `on_or_after`
    /// (dashboard: MCX CRUDEOIL).
    pub fn nearest_future(&self, exchange: &str, underlying: &str, on_or_after: NaiveDate) -> Option<&InstrumentRecord> {
        let chain = self.chain(exchange, underlying)?;
        chain
            .futures
            .iter()
            .map(|&i| &self.records[i])
            .find(|r| r.expiry.is_some_and(|e| e >= on_or_after))
    }

    /// Option rows of one expiry, sorted by strike then type.
    pub fn options_for_expiry(&self, exchange: &str, underlying: &str, expiry: NaiveDate) -> Vec<&InstrumentRecord> {
        self.chain(exchange, underlying)
            .map(|c| c.options.iter().map(|&i| &self.records[i]).filter(|r| r.expiry == Some(expiry)).collect())
            .unwrap_or_default()
    }
}
