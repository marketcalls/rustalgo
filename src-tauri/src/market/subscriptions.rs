//! Desired subscription set (owner: AGENT STREAM). Spec section 6.
//!
//! `token -> owners -> mode`; the effective mode of a token is the highest
//! requested (`ltp < quote < full`). A token is unsubscribed when its last
//! owner leaves. Refuse more than [`MAX_TOKENS`] tokens. Pure data structure;
//! the supervisor resends [`SubscriptionBook::desired`] on every new socket.

use std::collections::{BTreeMap, HashMap};

use crate::error::{AppError, AppResult};
use crate::symbols::InstrumentIndex;
use crate::types::{InstrumentRef, MdMode, SubscriptionOwner, SubscriptionView};

/// Kite's per-connection limit.
pub const MAX_TOKENS: usize = 3000;

/// One subscribed token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub instrument: InstrumentRef,
    pub owners: BTreeMap<SubscriptionOwner, MdMode>,
}

/// What the supervisor must send after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Subscribe(u32, MdMode),
    SetMode(u32, MdMode),
    Unsubscribe(u32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscriptionBook {
    entries: HashMap<u32, Entry>,
}

impl SubscriptionBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True when `token` is in the desired set.
    pub fn contains(&self, token: u32) -> bool {
        self.entries.contains_key(&token)
    }

    /// True when any token has this owner.
    pub fn has_owner(&self, owner: &SubscriptionOwner) -> bool {
        self.entries.values().any(|e| e.owners.contains_key(owner))
    }

    /// How many of `tokens` are not subscribed yet (for the limit check of a batch).
    pub fn count_new(&self, tokens: &[u32]) -> usize {
        let mut seen = std::collections::HashSet::new();
        tokens.iter().filter(|t| !self.entries.contains_key(t) && seen.insert(**t)).count()
    }

    /// The error returned when the limit would be exceeded.
    pub fn limit_error(&self, new: usize) -> AppError {
        AppError::validation(format!(
            "Kite allows at most {MAX_TOKENS} subscribed instruments on one connection. {} are subscribed and {new} more were asked for. Unsubscribe some first.",
            self.entries.len()
        ))
    }

    /// Adds `owner` at `mode` for `token` (replacing that owner's earlier mode).
    /// Errors above [`MAX_TOKENS`]. Returns what the socket must be told.
    pub fn add(&mut self, token: u32, instrument: InstrumentRef, owner: SubscriptionOwner, mode: MdMode) -> AppResult<Option<Change>> {
        match self.entries.get_mut(&token) {
            Some(e) => {
                let before = e.owners.values().copied().max();
                e.owners.insert(owner, mode);
                let after = e.owners.values().copied().max();
                Ok(match after {
                    Some(m) if Some(m) != before => Some(Change::SetMode(token, m)),
                    _ => None,
                })
            }
            None => {
                if self.entries.len() >= MAX_TOKENS {
                    return Err(self.limit_error(1));
                }
                let mut owners = BTreeMap::new();
                owners.insert(owner, mode);
                self.entries.insert(token, Entry { instrument, owners });
                Ok(Some(Change::Subscribe(token, mode)))
            }
        }
    }

    /// Removes `owner` from `token`. The last owner leaving unsubscribes the
    /// token; otherwise the effective mode may drop.
    pub fn remove(&mut self, token: u32, owner: &SubscriptionOwner) -> Option<Change> {
        let e = self.entries.get_mut(&token)?;
        let before = e.owners.values().copied().max();
        e.owners.remove(owner)?;
        match e.owners.values().copied().max() {
            None => {
                self.entries.remove(&token);
                Some(Change::Unsubscribe(token))
            }
            Some(m) if Some(m) != before => Some(Change::SetMode(token, m)),
            Some(_) => None,
        }
    }

    /// Removes `owner` everywhere (a paper order closed, positions emptied).
    pub fn remove_owner(&mut self, owner: &SubscriptionOwner) -> Vec<Change> {
        let mut tokens: Vec<u32> =
            self.entries.iter().filter(|(_, e)| e.owners.contains_key(owner)).map(|(t, _)| *t).collect();
        tokens.sort_unstable();
        tokens.into_iter().filter_map(|t| self.remove(t, owner)).collect()
    }

    /// Removes every owner for which `pred` is true, from every token (a chart
    /// window closed, a reloaded webview's leftovers). Same rules as
    /// [`SubscriptionBook::remove`]: a token whose last owner left is
    /// unsubscribed, otherwise its mode may drop.
    pub fn remove_owners_where(&mut self, pred: impl Fn(&SubscriptionOwner) -> bool) -> Vec<Change> {
        let mut tokens: Vec<u32> =
            self.entries.iter().filter(|(_, e)| e.owners.keys().any(&pred)).map(|(t, _)| *t).collect();
        tokens.sort_unstable();
        let mut changes = Vec::new();
        for t in tokens {
            let Some(e) = self.entries.get_mut(&t) else { continue };
            let before = e.owners.values().copied().max();
            e.owners.retain(|o, _| !pred(o));
            match e.owners.values().copied().max() {
                None => {
                    self.entries.remove(&t);
                    changes.push(Change::Unsubscribe(t));
                }
                Some(m) if Some(m) != before => changes.push(Change::SetMode(t, m)),
                Some(_) => {}
            }
        }
        changes
    }

    /// Highest requested mode, or `None` when not subscribed.
    pub fn effective_mode(&self, token: u32) -> Option<MdMode> {
        self.entries.get(&token).and_then(|e| e.owners.values().copied().max())
    }

    /// Whole desired set with effective modes (resent on every new socket).
    pub fn desired(&self) -> Vec<(u32, MdMode)> {
        self.entries
            .iter()
            .filter_map(|(t, e)| e.owners.values().copied().max().map(|m| (*t, m)))
            .collect()
    }

    /// IPC view of one token.
    pub fn view(&self, token: u32) -> Option<SubscriptionView> {
        let e = self.entries.get(&token)?;
        Some(SubscriptionView {
            symbol: e.instrument.symbol.clone(),
            exchange: e.instrument.exchange.clone(),
            token,
            mode: e.owners.values().copied().max()?,
            owners: e.owners.keys().cloned().collect(),
        })
    }

    /// After a new master contract: re-resolve every `(symbol, exchange)` to its
    /// current token and return the changes to send.
    ///
    /// An instrument whose token changed is unsubscribed under the old token
    /// and subscribed under the new one with the same owners. An instrument no
    /// longer in the master contract (an expired contract) is dropped. An
    /// empty index changes nothing.
    pub fn rekey(&mut self, index: &InstrumentIndex) -> Vec<Change> {
        if index.is_empty() {
            return Vec::new();
        }
        let mut tokens: Vec<u32> = self.entries.keys().copied().collect();
        tokens.sort_unstable();
        let mut changes = Vec::new();
        let mut moved: Vec<(u32, Entry)> = Vec::new();
        for old in tokens {
            let Some(e) = self.entries.get(&old) else { continue };
            match index.get(&e.instrument.exchange, &e.instrument.symbol).map(|r| r.token) {
                Some(new) if new == old => {}
                Some(new) => {
                    if let Some(e) = self.entries.remove(&old) {
                        changes.push(Change::Unsubscribe(old));
                        moved.push((new, e));
                    }
                }
                None => {
                    self.entries.remove(&old);
                    changes.push(Change::Unsubscribe(old));
                }
            }
        }
        for (new, e) in moved {
            let existed = self.entries.contains_key(&new);
            let entry = self.entries.entry(new).or_insert_with(|| Entry { instrument: e.instrument.clone(), owners: BTreeMap::new() });
            let before = entry.owners.values().copied().max();
            for (o, m) in e.owners {
                let cur = entry.owners.entry(o).or_insert(m);
                *cur = (*cur).max(m);
            }
            let after = entry.owners.values().copied().max();
            match (existed, after) {
                (false, Some(m)) => changes.push(Change::Subscribe(new, m)),
                (true, Some(m)) if Some(m) != before => changes.push(Change::SetMode(new, m)),
                _ => {}
            }
        }
        changes
    }

    /// All subscribed `(token, instrument)` pairs.
    pub fn instruments(&self) -> Vec<(u32, InstrumentRef)> {
        self.entries.iter().map(|(t, e)| (*t, e.instrument.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::InstrumentRecord;

    fn r(sym: &str) -> InstrumentRef {
        InstrumentRef { symbol: sym.into(), exchange: "MCX".into() }
    }

    fn paper(id: &str) -> SubscriptionOwner {
        SubscriptionOwner::PaperOrder(id.into())
    }

    #[test]
    fn effective_mode_is_the_highest_owner_mode() {
        let mut b = SubscriptionBook::new();
        assert_eq!(b.add(1, r("A"), SubscriptionOwner::Positions, MdMode::Quote).unwrap(), Some(Change::Subscribe(1, MdMode::Quote)));
        // Same owner, same mode: nothing to send.
        assert_eq!(b.add(1, r("A"), SubscriptionOwner::Positions, MdMode::Quote).unwrap(), None);
        // A higher mode from another owner upgrades.
        assert_eq!(b.add(1, r("A"), paper("P1"), MdMode::Full).unwrap(), Some(Change::SetMode(1, MdMode::Full)));
        // A lower mode from a third owner changes nothing.
        assert_eq!(b.add(1, r("A"), SubscriptionOwner::QuotePanel, MdMode::Ltp).unwrap(), None);
        assert_eq!(b.effective_mode(1), Some(MdMode::Full));
        let v = b.view(1).unwrap();
        assert_eq!(v.mode, MdMode::Full);
        assert_eq!(v.owners.len(), 3);
        // The full owner leaves: downgrade to quote.
        assert_eq!(b.remove(1, &paper("P1")), Some(Change::SetMode(1, MdMode::Quote)));
        // Removing an owner that is not there changes nothing.
        assert_eq!(b.remove(1, &paper("P1")), None);
        assert_eq!(b.remove(1, &SubscriptionOwner::QuotePanel), None);
        // The last owner leaves: unsubscribe.
        assert_eq!(b.remove(1, &SubscriptionOwner::Positions), Some(Change::Unsubscribe(1)));
        assert!(b.is_empty());
        assert_eq!(b.effective_mode(1), None);
    }

    #[test]
    fn same_owner_can_change_its_mode() {
        let mut b = SubscriptionBook::new();
        b.add(1, r("A"), SubscriptionOwner::DashboardView, MdMode::Full).unwrap();
        assert_eq!(b.add(1, r("A"), SubscriptionOwner::DashboardView, MdMode::Ltp).unwrap(), Some(Change::SetMode(1, MdMode::Ltp)));
    }

    #[test]
    fn remove_owner_everywhere() {
        let mut b = SubscriptionBook::new();
        b.add(1, r("A"), paper("P1"), MdMode::Full).unwrap();
        b.add(2, r("B"), paper("P1"), MdMode::Full).unwrap();
        b.add(2, r("B"), SubscriptionOwner::Positions, MdMode::Quote).unwrap();
        b.add(3, r("C"), SubscriptionOwner::Positions, MdMode::Quote).unwrap();
        let ch = b.remove_owner(&paper("P1"));
        assert_eq!(ch, vec![Change::Unsubscribe(1), Change::SetMode(2, MdMode::Quote)]);
        assert!(!b.has_owner(&paper("P1")));
        let mut d = b.desired();
        d.sort();
        assert_eq!(d, vec![(2, MdMode::Quote), (3, MdMode::Quote)]);
    }

    #[test]
    fn refuses_above_the_limit() {
        let mut b = SubscriptionBook::new();
        for t in 0..MAX_TOKENS as u32 {
            b.add(t + 1, r(&t.to_string()), SubscriptionOwner::QuotePanel, MdMode::Ltp).unwrap();
        }
        assert_eq!(b.len(), MAX_TOKENS);
        let e = b.add(999_999, r("X"), SubscriptionOwner::QuotePanel, MdMode::Ltp).unwrap_err();
        assert_eq!(e.kind, crate::error::ErrorKind::Validation);
        // Adding an owner to an existing token is still fine.
        assert!(b.add(1, r("0"), SubscriptionOwner::Positions, MdMode::Ltp).is_ok());
        assert_eq!(b.count_new(&[1, 999_999, 999_999, 1_000_000]), 2);
    }

    fn chart(window: &str, pane: &str) -> SubscriptionOwner {
        SubscriptionOwner::ChartView(crate::types::ChartViewOwner { window: window.into(), pane: pane.into() })
    }

    #[test]
    fn remove_owners_where_removes_only_matching_owners() {
        let mut b = SubscriptionBook::new();
        // Token 1: a chart-2 pane alone (full).
        b.add(1, r("A"), chart("chart-2", "single"), MdMode::Full).unwrap();
        // Token 2: chart-2 (full) above the watchlist (quote): the mode drops.
        b.add(2, r("B"), chart("chart-2", "single"), MdMode::Full).unwrap();
        b.add(2, r("B"), SubscriptionOwner::Watchlist, MdMode::Quote).unwrap();
        // Token 3: chart-2 and a main pane, both full: no change.
        b.add(3, r("C"), chart("chart-2", "single"), MdMode::Full).unwrap();
        b.add(3, r("C"), chart("main", "p1"), MdMode::Full).unwrap();
        // Token 4: untouched.
        b.add(4, r("D"), chart("chart-3", "single"), MdMode::Full).unwrap();
        let ch = b.remove_owners_where(|o| matches!(o, SubscriptionOwner::ChartView(c) if c.window == "chart-2"));
        assert_eq!(ch, vec![Change::Unsubscribe(1), Change::SetMode(2, MdMode::Quote)]);
        assert!(!b.contains(1));
        assert_eq!(b.effective_mode(2), Some(MdMode::Quote));
        assert_eq!(b.view(3).unwrap().owners, vec![chart("main", "p1")]);
        assert_eq!(b.view(4).unwrap().owners, vec![chart("chart-3", "single")]);
        // Nothing matches: nothing changes.
        assert!(b.remove_owners_where(|o| *o == SubscriptionOwner::QuotePanel).is_empty());
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn release_window_owners_predicate() {
        let mut b = SubscriptionBook::new();
        b.add(1, r("A"), chart("main", "p1"), MdMode::Full).unwrap();
        b.add(2, r("B"), chart("chart-2", "single"), MdMode::Full).unwrap();
        b.add(3, r("C"), chart("chart-3", "single"), MdMode::Full).unwrap();
        b.add(4, r("D"), SubscriptionOwner::Watchlist, MdMode::Quote).unwrap();
        b.add(5, r("E"), SubscriptionOwner::DashboardView, MdMode::Full).unwrap();
        // chart-2 leaves main panes, chart-3 and the watchlist alone.
        let ch = b.remove_owners_where(|o| crate::market::is_window_owner(o, "chart-2"));
        assert_eq!(ch, vec![Change::Unsubscribe(2)]);
        assert!(b.contains(1) && b.contains(3) && b.contains(4) && b.contains(5));
        // main removes its chart panes and the watchlist, not the dashboard.
        let ch = b.remove_owners_where(|o| crate::market::is_window_owner(o, "main"));
        assert_eq!(ch, vec![Change::Unsubscribe(1), Change::Unsubscribe(4)]);
        assert!(b.contains(3) && b.contains(5));
    }

    fn rec(sym: &str, token: u32) -> InstrumentRecord {
        InstrumentRecord {
            symbol: sym.into(),
            exchange: "MCX".into(),
            brsymbol: sym.into(),
            brexchange: "MCX".into(),
            token,
            exchange_token: None,
            name: None,
            expiry: None,
            strike_paise: None,
            strike_text: None,
            instrument_type: "FUT".into(),
            segment: "MCX-FUT".into(),
            lot_size: 1,
            tick_size: 1.0,
            tick_size_paise: Some(100),
            tradable: true,
        }
    }

    #[test]
    fn rekey_moves_changed_tokens_and_drops_missing() {
        let mut b = SubscriptionBook::new();
        b.add(10, r("A"), SubscriptionOwner::DashboardView, MdMode::Full).unwrap();
        b.add(20, r("B"), SubscriptionOwner::Positions, MdMode::Quote).unwrap();
        b.add(30, r("GONE"), SubscriptionOwner::Positions, MdMode::Quote).unwrap();
        let index = InstrumentIndex::build(vec![rec("A", 10), rec("B", 21)], 2);
        let ch = b.rekey(&index);
        assert_eq!(ch, vec![Change::Unsubscribe(20), Change::Unsubscribe(30), Change::Subscribe(21, MdMode::Quote)]);
        assert!(b.contains(10) && b.contains(21) && !b.contains(20) && !b.contains(30));
        assert_eq!(b.view(21).unwrap().symbol, "B");
        // Empty index: nothing changes.
        assert!(b.rekey(&InstrumentIndex::empty()).is_empty());
        assert_eq!(b.len(), 2);
    }
}
