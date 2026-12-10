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

    /// Adds `owner` at `mode` for `token`. Errors above [`MAX_TOKENS`].
    pub fn add(&mut self, token: u32, instrument: InstrumentRef, owner: SubscriptionOwner, mode: MdMode) -> AppResult<Option<Change>> {
        let _ = (token, instrument, owner, mode);
        Err(AppError::not_implemented("subscription add"))
    }

    /// Removes `owner` from `token`.
    pub fn remove(&mut self, token: u32, owner: &SubscriptionOwner) -> Option<Change> {
        let _ = (token, owner);
        todo!("AGENT STREAM: subscription remove")
    }

    /// Removes `owner` everywhere (a paper order closed, positions emptied).
    pub fn remove_owner(&mut self, owner: &SubscriptionOwner) -> Vec<Change> {
        let _ = owner;
        todo!("AGENT STREAM: remove owner")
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
    pub fn rekey(&mut self, index: &InstrumentIndex) -> Vec<Change> {
        let _ = index;
        todo!("AGENT STREAM: re-resolve tokens after InstrumentsLoaded")
    }
}
