//! LatestStore: conflated latest values per token (owner: AGENT STREAM).
//! Spec section 6.
//!
//! - One slot per token with the latest merged values. Merge only the fields
//!   present in each packet kind; update LTP only when above 0.
//! - Each consumer (UI ticks, paper engine, positions MTM) registers once and
//!   gets its own dirty set and `Notify`. `apply` marks the token dirty for
//!   every consumer and wakes them; a consumer drains its dirty tokens.
//! - Consumers that ask for windows (the paper engine) also get the min and max
//!   LTP since their last drain, so stop triggers between drains are not lost.
//! - The lock is a short `parking_lot::Mutex`; it is never held across an await.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::kite::parser::Packet;
use crate::money::Paise;
use crate::symbols::InstrumentRecord;
use crate::types::{Depth, MdMode, TickView};

/// A price older than this is stale (never drives paper fills).
pub const STALE_AFTER_MS: i64 = 10_000;

/// Latest merged values for one token.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Slot {
    pub token: u32,
    /// Highest packet mode seen.
    pub mode: Option<MdMode>,
    pub ltp_paise: Paise,
    /// When `ltp_paise` last changed (UTC epoch ms). Freshness is based on this.
    pub ltp_at_ms: i64,
    pub last_quantity: Option<i64>,
    pub average_price_paise: Option<Paise>,
    pub volume: Option<i64>,
    pub buy_quantity: Option<i64>,
    pub sell_quantity: Option<i64>,
    pub open_paise: Option<Paise>,
    pub high_paise: Option<Paise>,
    pub low_paise: Option<Paise>,
    pub close_paise: Option<Paise>,
    pub change_paise: Option<Paise>,
    pub last_trade_time_ms: Option<i64>,
    pub oi: Option<i64>,
    pub oi_day_high: Option<i64>,
    pub oi_day_low: Option<i64>,
    pub exchange_time_ms: Option<i64>,
    pub depth: Option<Depth>,
    /// When the last packet for this token arrived.
    pub received_at_ms: i64,
}

impl Slot {
    /// True when the LTP is older than [`STALE_AFTER_MS`] or was never set.
    pub fn is_stale(&self, now_ms: i64) -> bool {
        self.ltp_paise <= 0 || now_ms - self.ltp_at_ms > STALE_AFTER_MS
    }

    /// Best bid from depth, when present.
    pub fn best_bid(&self) -> Option<Paise> {
        self.depth.as_ref().and_then(|d| d.buy.first()).map(|l| l.price_paise).filter(|p| *p > 0)
    }

    /// Best ask from depth, when present.
    pub fn best_ask(&self) -> Option<Paise> {
        self.depth.as_ref().and_then(|d| d.sell.first()).map(|l| l.price_paise).filter(|p| *p > 0)
    }

    /// IPC shape for `md:ticks` and `get_latest_ticks`.
    pub fn to_tick_view(&self, instrument: &InstrumentRecord, now_ms: i64) -> TickView {
        let _ = (instrument, now_ms);
        todo!("AGENT STREAM: slot to TickView (change and changePct from close)")
    }
}

/// One drained token for a consumer.
#[derive(Debug, Clone, PartialEq)]
pub struct Drained {
    pub slot: Slot,
    /// Min and max LTP since this consumer's previous drain (window consumers only).
    pub window: Option<(Paise, Paise)>,
}

struct ConsumerState {
    name: &'static str,
    dirty: HashSet<u32>,
    windows: Option<HashMap<u32, (Paise, Paise)>>,
    /// Woken by `apply` (AGENT STREAM).
    #[allow(dead_code)]
    notify: Arc<Notify>,
}

#[derive(Default)]
struct StoreInner {
    slots: HashMap<u32, Slot>,
    consumers: Vec<ConsumerState>,
}

/// Conflated tick store shared by the ticker and its consumers.
#[derive(Default)]
pub struct LatestStore {
    inner: Mutex<StoreInner>,
}

impl LatestStore {
    pub fn new() -> Arc<LatestStore> {
        Arc::new(LatestStore::default())
    }

    /// Merges one packet, marks the token dirty for every consumer and wakes them.
    pub fn apply(&self, packet: &Packet, received_at_ms: i64) {
        let _ = (packet, received_at_ms);
        todo!("AGENT STREAM: merge rules")
    }

    /// Current slot for a token.
    pub fn get(&self, token: u32) -> Option<Slot> {
        self.inner.lock().slots.get(&token).cloned()
    }

    /// Drops a token that is no longer subscribed.
    pub fn remove(&self, token: u32) {
        let mut inner = self.inner.lock();
        inner.slots.remove(&token);
        for c in inner.consumers.iter_mut() {
            c.dirty.remove(&token);
            if let Some(w) = c.windows.as_mut() {
                w.remove(&token);
            }
        }
    }

    /// Registers a consumer. `track_windows` keeps min and max LTP between drains.
    pub fn register(self: &Arc<Self>, name: &'static str, track_windows: bool) -> TickConsumer {
        let notify = Arc::new(Notify::new());
        let mut inner = self.inner.lock();
        let id = inner.consumers.len();
        inner.consumers.push(ConsumerState {
            name,
            dirty: HashSet::new(),
            windows: track_windows.then(HashMap::new),
            notify: notify.clone(),
        });
        TickConsumer { store: self.clone(), id, notify }
    }

    fn drain_consumer(&self, id: usize) -> Vec<Drained> {
        let _ = id;
        todo!("AGENT STREAM: drain dirty tokens for one consumer")
    }

    /// Consumer names (diagnostics).
    pub fn consumer_names(&self) -> Vec<&'static str> {
        self.inner.lock().consumers.iter().map(|c| c.name).collect()
    }
}

/// A registered consumer.
pub struct TickConsumer {
    store: Arc<LatestStore>,
    id: usize,
    notify: Arc<Notify>,
}

impl TickConsumer {
    /// Waits until at least one token became dirty for this consumer.
    pub async fn changed(&self) {
        self.notify.notified().await
    }

    /// Takes this consumer's dirty tokens.
    pub fn drain(&self) -> Vec<Drained> {
        self.store.drain_consumer(self.id)
    }
}
