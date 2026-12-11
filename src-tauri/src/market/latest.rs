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
//! - Only tracked tokens (subscribed through `MarketDataHandle`) get a slot;
//!   packets for other tokens (late packets after an unsubscribe) are dropped.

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
    /// When the last valid LTP (above 0) arrived (UTC epoch ms). Freshness is
    /// based on this.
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
    ///
    /// `changePaise` is `ltp - close` when both are known (Kite's own change
    /// field for index packets otherwise); `changePct` is relative to the close.
    pub fn to_tick_view(&self, instrument: &InstrumentRecord, now_ms: i64) -> TickView {
        let ltp = (self.ltp_paise > 0).then_some(self.ltp_paise);
        let close = self.close_paise.filter(|c| *c > 0);
        let change = match (ltp, close) {
            (Some(l), Some(c)) => Some(l - c),
            _ => self.change_paise,
        };
        let change_pct = match (change, close) {
            (Some(ch), Some(c)) => Some(((ch as f64) * 10_000.0 / (c as f64)).round() / 100.0),
            _ => None,
        };
        TickView {
            symbol: instrument.symbol.clone(),
            exchange: instrument.exchange.clone(),
            token: self.token,
            mode: self.mode.unwrap_or(MdMode::Ltp),
            ltp_paise: self.ltp_paise.max(0),
            last_quantity: self.last_quantity,
            average_price_paise: self.average_price_paise,
            volume: self.volume,
            buy_quantity: self.buy_quantity,
            sell_quantity: self.sell_quantity,
            open_paise: self.open_paise,
            high_paise: self.high_paise,
            low_paise: self.low_paise,
            close_paise: self.close_paise,
            change_paise: change,
            change_pct,
            last_trade_time_ms: self.last_trade_time_ms,
            oi: self.oi,
            oi_day_high: self.oi_day_high,
            oi_day_low: self.oi_day_low,
            exchange_time_ms: self.exchange_time_ms,
            depth: self.depth.clone(),
            received_at_ms: self.received_at_ms,
            stale: self.is_stale(now_ms),
            // Filled by the UI tick emitter from its drained window (charts).
            window_high_paise: None,
            window_low_paise: None,
        }
    }

    /// Merges the fields present in one packet. LTP only when above 0.
    pub fn merge(&mut self, p: &Packet, received_at_ms: i64) {
        if let Some(kind) = p.kind {
            let m = kind.mode();
            self.mode = Some(self.mode.map_or(m, |old| old.max(m)));
        }
        if p.ltp_paise > 0 {
            self.ltp_paise = p.ltp_paise;
            self.ltp_at_ms = received_at_ms;
        }
        fn set<T: Clone>(dst: &mut Option<T>, src: &Option<T>) {
            if src.is_some() {
                dst.clone_from(src);
            }
        }
        set(&mut self.last_quantity, &p.last_quantity);
        set(&mut self.average_price_paise, &p.average_price_paise);
        set(&mut self.volume, &p.volume);
        set(&mut self.buy_quantity, &p.buy_quantity);
        set(&mut self.sell_quantity, &p.sell_quantity);
        set(&mut self.open_paise, &p.open_paise);
        set(&mut self.high_paise, &p.high_paise);
        set(&mut self.low_paise, &p.low_paise);
        set(&mut self.close_paise, &p.close_paise);
        set(&mut self.change_paise, &p.change_paise);
        set(&mut self.last_trade_time_ms, &p.last_trade_time_ms);
        set(&mut self.oi, &p.oi);
        set(&mut self.oi_day_high, &p.oi_day_high);
        set(&mut self.oi_day_low, &p.oi_day_low);
        set(&mut self.exchange_time_ms, &p.exchange_time_ms);
        set(&mut self.depth, &p.depth);
        self.received_at_ms = received_at_ms;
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
    /// Woken by `apply`.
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

    /// Starts keeping a slot for `token` (called when it gets subscribed).
    pub fn track(&self, token: u32) {
        self.inner.lock().slots.entry(token).or_insert_with(|| Slot { token, ..Slot::default() });
    }

    /// True when `token` has a slot.
    pub fn is_tracked(&self, token: u32) -> bool {
        self.inner.lock().slots.contains_key(&token)
    }

    /// Merges one packet, marks the token dirty for every consumer and wakes
    /// them. Returns false (and changes nothing) for an untracked token.
    pub fn apply(&self, packet: &Packet, received_at_ms: i64) -> bool {
        let wake: Vec<Arc<Notify>> = {
            let mut guard = self.inner.lock();
            let inner = &mut *guard;
            let Some(slot) = inner.slots.get_mut(&packet.token) else {
                return false;
            };
            slot.merge(packet, received_at_ms);
            let token = packet.token;
            let ltp = packet.ltp_paise;
            inner
                .consumers
                .iter_mut()
                .map(|c| {
                    c.dirty.insert(token);
                    if let (Some(w), true) = (c.windows.as_mut(), ltp > 0) {
                        w.entry(token)
                            .and_modify(|(lo, hi)| {
                                *lo = (*lo).min(ltp);
                                *hi = (*hi).max(ltp);
                            })
                            .or_insert((ltp, ltp));
                    }
                    c.notify.clone()
                })
                .collect()
        };
        for n in wake {
            n.notify_one();
        }
        true
    }

    /// Number of tracked tokens.
    pub fn len(&self) -> usize {
        self.inner.lock().slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
        let mut guard = self.inner.lock();
        let inner = &mut *guard;
        let Some(c) = inner.consumers.get_mut(id) else { return Vec::new() };
        let dirty = std::mem::take(&mut c.dirty);
        let mut out = Vec::with_capacity(dirty.len());
        for token in dirty {
            let window = c.windows.as_mut().and_then(|w| w.remove(&token));
            if let Some(slot) = inner.slots.get(&token) {
                out.push(Drained { slot: slot.clone(), window });
            }
        }
        out.sort_by_key(|d| d.slot.token);
        out
    }

    fn reset_window(&self, id: usize, token: u32) {
        let mut inner = self.inner.lock();
        if let Some(w) = inner.consumers.get_mut(id).and_then(|c| c.windows.as_mut()) {
            w.remove(&token);
        }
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

    /// Forgets the min and max collected for `token` so far. The paper engine
    /// calls it when an order is accepted, so prices printed before the order
    /// existed can never trigger it.
    pub fn reset_window(&self, token: u32) {
        self.store.reset_window(self.id, token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kite::parser::tests::{full_packet, ltp_packet, message, quote_packet};
    use crate::kite::parser::{parse_binary, PacketKind};
    use crate::types::Level;

    const T: u32 = 147523591;

    fn pkt(bytes: Vec<u8>) -> Packet {
        parse_binary(&message(&[bytes])).packets.remove(0)
    }

    #[test]
    fn untracked_tokens_are_ignored() {
        let s = LatestStore::new();
        assert!(!s.apply(&pkt(ltp_packet(T, 100)), 1));
        assert!(s.get(T).is_none());
        s.track(T);
        assert!(s.apply(&pkt(ltp_packet(T, 100)), 1));
        assert_eq!(s.get(T).unwrap().ltp_paise, 100);
    }

    #[test]
    fn merge_keeps_fields_missing_from_the_packet_kind() {
        let s = LatestStore::new();
        s.track(T);
        s.apply(&pkt(full_packet(T, 512_300, 512_200, 512_400)), 1_000);
        let full = s.get(T).unwrap();
        assert_eq!(full.mode, Some(MdMode::Full));
        assert_eq!(full.best_bid(), Some(512_200));
        assert_eq!(full.best_ask(), Some(512_400));
        // An LTP packet must not erase depth, OHLC or OI.
        s.apply(&pkt(ltp_packet(T, 512_500)), 2_000);
        let after = s.get(T).unwrap();
        assert_eq!(after.ltp_paise, 512_500);
        assert_eq!(after.ltp_at_ms, 2_000);
        assert_eq!(after.depth, full.depth);
        assert_eq!(after.close_paise, full.close_paise);
        assert_eq!(after.oi, Some(9_000));
        assert_eq!(after.mode, Some(MdMode::Full));
        assert_eq!(after.received_at_ms, 2_000);
        // A quote packet updates OHLC but keeps depth.
        s.apply(&pkt(quote_packet(T, 512_600)), 3_000);
        let q = s.get(T).unwrap();
        assert_eq!(q.close_paise, Some(512_550));
        assert_eq!(q.depth, full.depth);
    }

    #[test]
    fn ltp_updates_only_when_positive() {
        let s = LatestStore::new();
        s.track(T);
        s.apply(&pkt(ltp_packet(T, 100)), 1_000);
        s.apply(&pkt(ltp_packet(T, 0)), 5_000);
        s.apply(&pkt(ltp_packet(T, -3)), 6_000);
        let slot = s.get(T).unwrap();
        assert_eq!(slot.ltp_paise, 100);
        assert_eq!(slot.ltp_at_ms, 1_000);
        assert_eq!(slot.received_at_ms, 6_000);
    }

    #[test]
    fn freshness_and_best_prices() {
        let mut slot = Slot { token: T, ..Slot::default() };
        assert!(slot.is_stale(0));
        slot.ltp_paise = 100;
        slot.ltp_at_ms = 1_000;
        assert!(!slot.is_stale(1_000 + STALE_AFTER_MS));
        assert!(slot.is_stale(1_001 + STALE_AFTER_MS));
        // Zero-price levels mean an empty side.
        slot.depth = Some(Depth {
            buy: vec![Level { price_paise: 0, quantity: 0, orders: 0 }],
            sell: vec![Level { price_paise: 105, quantity: 1, orders: 1 }],
        });
        assert_eq!(slot.best_bid(), None);
        assert_eq!(slot.best_ask(), Some(105));
    }

    #[tokio::test]
    async fn consumers_drain_their_own_dirty_sets_and_windows() {
        let s = LatestStore::new();
        s.track(T);
        s.track(7);
        let ui = s.register("ui", false);
        let paper = s.register("paper", true);
        for (ltp, at) in [(100, 1), (90, 2), (130, 3), (110, 4)] {
            s.apply(&pkt(ltp_packet(T, ltp)), at);
        }
        // Woken (permit stored by notify_one).
        tokio::time::timeout(std::time::Duration::from_millis(100), paper.changed()).await.unwrap();
        let d = paper.drain();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].slot.ltp_paise, 110);
        assert_eq!(d[0].window, Some((90, 130)));
        // Second drain is empty; the window restarts.
        assert!(paper.drain().is_empty());
        s.apply(&pkt(ltp_packet(T, 120)), 5);
        assert_eq!(paper.drain()[0].window, Some((120, 120)));
        // A reset forgets what was collected so far; later ticks start a new window.
        s.apply(&pkt(ltp_packet(T, 50)), 4);
        paper.reset_window(T);
        s.apply(&pkt(ltp_packet(T, 140)), 5);
        assert_eq!(paper.drain()[0].window, Some((140, 140)));
        // The UI consumer still has its own dirty token and no window.
        let u = ui.drain();
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].window, None);
        assert_eq!(u[0].slot.ltp_paise, 140);
        // Removing a token clears pending state.
        s.apply(&pkt(ltp_packet(T, 125)), 6);
        s.remove(T);
        assert!(ui.drain().is_empty());
        assert!(paper.drain().is_empty());
        assert_eq!(s.consumer_names(), vec!["ui", "paper"]);
    }

    #[test]
    fn tick_view_change_from_close() {
        let s = LatestStore::new();
        s.track(T);
        s.apply(&pkt(quote_packet(T, 512_300)), 1_000);
        let rec = InstrumentRecord {
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            brsymbol: "CRUDEOIL26DECFUT".into(),
            brexchange: "MCX".into(),
            token: T,
            exchange_token: None,
            name: Some("CRUDEOIL".into()),
            expiry: None,
            strike_paise: None,
            strike_text: None,
            instrument_type: "FUT".into(),
            segment: "MCX-FUT".into(),
            lot_size: 1,
            tick_size: 1.0,
            tick_size_paise: Some(100),
            tradable: true,
        };
        let v = s.get(T).unwrap().to_tick_view(&rec, 2_000);
        assert_eq!(v.symbol, "CRUDEOIL18DEC26FUT");
        assert_eq!(v.mode, MdMode::Quote);
        assert_eq!(v.close_paise, Some(512_250));
        assert_eq!(v.change_paise, Some(50));
        assert_eq!(v.change_pct, Some(0.01));
        assert!(!v.stale);
        assert!(s.get(T).unwrap().to_tick_view(&rec, 20_000).stale);
        assert_eq!(PacketKind::Quote.mode(), MdMode::Quote);
    }
}
