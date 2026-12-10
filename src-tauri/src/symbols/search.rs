//! Ranked symbol search (owner: AGENT KITE). Spec section 5.
//!
//! Multi-term: every whitespace-separated term must match one of symbol,
//! brsymbol, name or token. Rank per term: exact, then prefix, then substring
//! (symbol before brsymbol before name). Results are ordered by the summed
//! rank, then tradable rows first, then shorter symbols, then alphabetically.
//! Optional exchange filter (OpenAlgo or Kite exchange), default limit 50.
//! Matching is ASCII case-insensitive. An empty query returns nothing.

use crate::types::SymbolRow;

use super::index::InstrumentIndex;
use super::transform::InstrumentRecord;

/// Default and maximum result count.
pub const DEFAULT_LIMIT: usize = 50;

fn ci_eq(hay: &str, needle: &str) -> bool {
    hay.len() == needle.len() && hay.eq_ignore_ascii_case(needle)
}

fn ci_starts_with(hay: &str, needle: &str) -> bool {
    hay.len() >= needle.len() && hay.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
}

fn ci_contains(hay: &str, needle: &str) -> bool {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() {
        return true;
    }
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Best (lowest) rank of one term against one record, or `None` when no field matches.
fn term_rank(r: &InstrumentRecord, term: &str, token_term: Option<u32>) -> Option<u32> {
    let name = r.name.as_deref().unwrap_or("");
    if ci_eq(&r.symbol, term) {
        return Some(0);
    }
    if ci_eq(&r.brsymbol, term) || token_term == Some(r.token) {
        return Some(1);
    }
    if ci_eq(name, term) {
        return Some(2);
    }
    if ci_starts_with(&r.symbol, term) {
        return Some(3);
    }
    if ci_starts_with(&r.brsymbol, term) {
        return Some(4);
    }
    if ci_starts_with(name, term) {
        return Some(5);
    }
    if ci_contains(&r.symbol, term) {
        return Some(6);
    }
    if ci_contains(&r.brsymbol, term) {
        return Some(7);
    }
    if ci_contains(name, term) {
        return Some(8);
    }
    None
}

/// Searches the index.
pub fn search(index: &InstrumentIndex, query: &str, exchange: Option<&str>, limit: usize) -> Vec<SymbolRow> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<Option<u32>> = terms.iter().map(|t| t.parse::<u32>().ok()).collect();
    let limit = if limit == 0 { DEFAULT_LIMIT } else { limit.min(DEFAULT_LIMIT) };
    let exchange = exchange.map(str::trim).filter(|e| !e.is_empty());

    let mut hits: Vec<(u32, usize)> = Vec::new();
    'records: for (i, r) in index.records().iter().enumerate() {
        if let Some(ex) = exchange {
            if !r.exchange.eq_ignore_ascii_case(ex) && !r.brexchange.eq_ignore_ascii_case(ex) {
                continue;
            }
        }
        let mut score = 0u32;
        for (t, tok) in terms.iter().zip(tokens.iter()) {
            match term_rank(r, t, *tok) {
                Some(rank) => score += rank,
                None => continue 'records,
            }
        }
        hits.push((score, i));
    }
    let recs = index.records();
    hits.sort_by(|&(sa, a), &(sb, b)| {
        let (ra, rb) = (&recs[a], &recs[b]);
        sa.cmp(&sb)
            .then_with(|| rb.tradable.cmp(&ra.tradable))
            .then_with(|| ra.symbol.len().cmp(&rb.symbol.len()))
            .then_with(|| ra.symbol.cmp(&rb.symbol))
            .then_with(|| ra.exchange.cmp(&rb.exchange))
    });
    hits.into_iter().take(limit).map(|(_, i)| recs[i].to_symbol_row()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_helpers() {
        assert!(ci_eq("Nifty", "NIFTY"));
        assert!(ci_starts_with("CRUDEOIL18DEC26FUT", "crude"));
        assert!(ci_contains("CRUDEOIL18DEC26FUT", "dec26"));
        assert!(!ci_contains("ABC", "ABCD"));
    }
}
