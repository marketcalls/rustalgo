//! Ranked symbol search (owner: AGENT KITE). Spec section 5.
//!
//! Multi-term: every whitespace-separated term must match one of symbol,
//! brsymbol, name or token. Rank per term: exact, then prefix, then substring.
//! Optional exchange filter, default limit 50.

use crate::types::SymbolRow;

use super::index::InstrumentIndex;

/// Default and maximum result count.
pub const DEFAULT_LIMIT: usize = 50;

/// Searches the index.
pub fn search(index: &InstrumentIndex, query: &str, exchange: Option<&str>, limit: usize) -> Vec<SymbolRow> {
    let _ = (index, query, exchange, limit);
    todo!("AGENT KITE: ranked search")
}
