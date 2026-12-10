//! PaperEngine tests (owner: AGENT STREAM): fills through the engine, margin
//! block and release, netting with realised P&L, funds identity, square-off
//! and rollover idempotence, events after commit.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;

use arc_swap::ArcSwap;
use futures_util::future::BoxFuture;
use parking_lot::Mutex;

use crate::clock::{ist_ms, FixedClock, SharedClock};
use crate::db::journal::Journal;
use crate::db::Db;
use crate::events::{AppEvent, EventBus};
use crate::kite::rest::KiteMarginOrderParams;
use crate::market::latest::{Drained, Slot};
use crate::money::Paise;
use crate::symbols::{InstrumentIndex, InstrumentRecord};
use crate::types::{
    Action, BookData, BookView, Depth, InstrumentRef, Level, OrderChanges, OrderRequest, PlaceOutcome, PriceType,
    Product,
};

use super::engine::{EngineDeps, MarginSource, PaperEngine, PaperFeed, SQUAREOFF_TAG};
use super::store;

const FUT: &str = "NIFTY29DEC26FUT";
const FUT_TOKEN: u32 = 100;
const EQ: &str = "SBIN";
const EQ_TOKEN: u32 = 200;
const CAPITAL: Paise = 1_000_000_000;
/// An MCX contract without a seeded multiplier.
const COPPER: &str = "COPPER31DEC26FUT";
const COPPER_TOKEN: u32 = 300;

struct StubMargin {
    total: AtomicI64,
    calls: AtomicUsize,
    /// Quantity of the last margin request.
    last_qty: AtomicI64,
    /// Time the margin call takes (advances the test clock).
    delay_ms: AtomicI64,
    clock: Arc<FixedClock>,
}

impl MarginSource for StubMargin {
    fn order_margin(&self, params: KiteMarginOrderParams) -> BoxFuture<'static, Result<Paise, String>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.last_qty.store(params.quantity, Ordering::SeqCst);
        self.clock.advance_ms(self.delay_ms.load(Ordering::SeqCst));
        let total = self.total.load(Ordering::SeqCst);
        Box::pin(async move { if total < 0 { Err("no session".into()) } else { Ok(total) } })
    }
}

#[derive(Default)]
struct StubFeed {
    slots: Mutex<HashMap<u32, Slot>>,
    watched: Mutex<HashSet<String>>,
}

impl PaperFeed for StubFeed {
    fn watch(&self, order_id: &str, _instrument: InstrumentRef) {
        self.watched.lock().insert(order_id.to_string());
    }
    fn unwatch(&self, order_id: &str) {
        self.watched.lock().remove(order_id);
    }
    fn slot(&self, token: u32) -> Option<Slot> {
        self.slots.lock().get(&token).cloned()
    }
}

fn record(symbol: &str, exchange: &str, token: u32, lot: i64, segment: &str) -> InstrumentRecord {
    InstrumentRecord {
        symbol: symbol.into(),
        exchange: exchange.into(),
        brsymbol: symbol.into(),
        brexchange: exchange.into(),
        token,
        exchange_token: None,
        name: Some("NIFTY".into()),
        expiry: None,
        strike_paise: None,
        strike_text: None,
        instrument_type: if exchange == "NFO" { "FUT".into() } else { "EQ".into() },
        segment: segment.into(),
        lot_size: lot,
        tick_size: 0.05,
        tick_size_paise: Some(5),
        tradable: true,
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    clock: Arc<FixedClock>,
    db: Db,
    bus: EventBus,
    margin: Arc<StubMargin>,
    feed: Arc<StubFeed>,
    engine: PaperEngine,
}

impl Harness {
    /// Thursday 2026-12-10, 10:00 IST.
    async fn new() -> Harness {
        Harness::at(ist_ms(2026, 12, 10, 10, 0, 0)).await
    }

    async fn at(ms: i64) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(FixedClock::new(ms));
        let shared: SharedClock = clock.clone();
        let db = Db::open_in_dir(dir.path(), &shared).unwrap();
        let bus = EventBus::new(shared.clone());
        let journal = Journal::new(db.clone(), bus.clone());
        let mut copper = record(COPPER, "MCX", COPPER_TOKEN, 1, "MCX-FUT");
        copper.name = Some("COPPER".into());
        copper.instrument_type = "FUT".into();
        let index = InstrumentIndex::build(
            vec![record(FUT, "NFO", FUT_TOKEN, 65, "NFO-FUT"), record(EQ, "NSE", EQ_TOKEN, 1, "NSE"), copper],
            1,
        );
        let margin = Arc::new(StubMargin {
            total: AtomicI64::new(15_000_000),
            calls: AtomicUsize::new(0),
            last_qty: AtomicI64::new(0),
            delay_ms: AtomicI64::new(0),
            clock: clock.clone(),
        });
        let deps = EngineDeps {
            db: db.clone(),
            bus: bus.clone(),
            clock: shared,
            journal,
            index: Arc::new(ArcSwap::from_pointee(index)),
            margin: margin.clone(),
        };
        let mut engine = PaperEngine::load(deps).await.unwrap();
        let feed = Arc::new(StubFeed::default());
        engine.attach_feed(feed.clone());
        Harness { _dir: dir, clock, db, bus, margin, feed, engine }
    }

    fn now(&self) -> i64 {
        use crate::clock::Clock;
        self.clock.now_utc_ms()
    }

    /// Sets a fresh price for a token and returns it as one drain.
    fn tick(&self, token: u32, ltp: Paise, bid: Paise, ask: Paise, window: Option<(Paise, Paise)>) -> Vec<Drained> {
        let now = self.now();
        let level = |p| Level { price_paise: p, quantity: 100, orders: 1 };
        let slot = Slot {
            token,
            ltp_paise: ltp,
            ltp_at_ms: now,
            received_at_ms: now,
            close_paise: Some(ltp),
            depth: Some(Depth { buy: vec![level(bid)], sell: vec![level(ask)] }),
            ..Slot::default()
        };
        self.feed.slots.lock().insert(token, slot.clone());
        vec![Drained { slot, window }]
    }

    fn advance(&self, ms: i64) {
        self.clock.advance_ms(ms);
    }

    fn account(&self) -> store::AccountRow {
        self.db.read_blocking(store::load_account).unwrap()
    }

    fn order(&self, id: &str) -> store::PaperOrderRow {
        let id = id.to_string();
        self.db.read_blocking(move |c| store::get_order(c, &id)).unwrap().unwrap()
    }

    fn position(&self, symbol: &str, product: &str) -> Option<store::PositionDbRow> {
        let (s, p) = (symbol.to_string(), product.to_string());
        let exch = if symbol == EQ { "NSE" } else { "NFO" };
        self.db.read_blocking(move |c| store::load_position(c, store::load_account(c)?.account_epoch, exch, &s, &p)).unwrap()
    }

    async fn place(&mut self, req: OrderRequest) -> String {
        let r = self.engine.place(req).await.unwrap();
        assert_eq!(r.outcome, PlaceOutcome::Accepted, "{:?}", r.message);
        r.order_id.unwrap()
    }
}

fn fut(action: Action, qty: i64, pt: PriceType, price: Option<Paise>, trigger: Option<Paise>, product: Product) -> OrderRequest {
    OrderRequest {
        symbol: FUT.into(),
        exchange: "NFO".into(),
        action,
        quantity: qty,
        price_type: pt,
        product,
        price_paise: price,
        trigger_price_paise: trigger,
    }
}

fn eq(action: Action, qty: i64, pt: PriceType, price: Option<Paise>, product: Product) -> OrderRequest {
    OrderRequest {
        symbol: EQ.into(),
        exchange: "NSE".into(),
        action,
        quantity: qty,
        price_type: pt,
        product,
        price_paise: price,
        trigger_price_paise: None,
    }
}

#[tokio::test]
async fn market_buy_fills_at_best_ask_after_latency_and_moves_margin() {
    let mut h = Harness::new().await;
    let mut events = h.bus.subscribe();
    let id = h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    assert_eq!(id, "PAPER-20261210-000001");
    assert!(h.feed.watched.lock().contains(&id));
    assert_eq!(h.account().used_margin_paise, 15_000_000);
    // Events come after the commit: OrderUpdate, then PaperCommitted.
    let kinds: Vec<&str> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.kind()).collect();
    assert_eq!(&kinds[..2], &["OrderUpdate", "PaperCommitted"]);

    // A tick before the latency has passed does not fill.
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "OPEN");

    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.engine.on_ticks(d).await;
    let o = h.order(&id);
    assert_eq!((o.status.as_str(), o.average_price_paise, o.margin_blocked_paise), ("COMPLETE", Some(2_600_500), 0));
    assert!(h.engine.working().next().is_none());
    assert!(h.feed.watched.lock().is_empty());
    let p = h.position(FUT, "NRML").unwrap();
    assert_eq!((p.net_qty(), p.buy_value_paise, p.margin_blocked_paise), (65, 65 * 2_600_500, 15_000_000));
    // The block moved from the order to the position; used margin is unchanged.
    assert_eq!(h.account().used_margin_paise, 15_000_000);
    match h.engine.book(BookView::Trades).await.unwrap() {
        BookData::Trades(t) => {
            assert_eq!(t.len(), 1);
            assert_eq!((t[0].trade_id.as_str(), t[0].price_paise), ("PT-20261210-000001", 2_600_500));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn limit_rests_then_fills_at_the_better_price() {
    let mut h = Harness::new().await;
    let id = h.place(eq(Action::Buy, 10, PriceType::Limit, Some(79_000), Product::Mis)).await;
    h.advance(300);
    let d = h.tick(EQ_TOKEN, 80_000, 79_950, 80_050, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "OPEN");
    h.advance(1_000);
    let d = h.tick(EQ_TOKEN, 78_900, 78_850, 78_950, None);
    h.engine.on_ticks(d).await;
    let o = h.order(&id);
    assert_eq!((o.status.as_str(), o.average_price_paise), ("COMPLETE", Some(78_950)));
}

#[tokio::test]
async fn stop_loss_triggers_on_the_window_and_a_gap_stays_open() {
    let mut h = Harness::new().await;
    h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    // SL BUY: trigger 26,100, limit 26,120.
    let id = h.place(fut(Action::Buy, 65, PriceType::Sl, Some(2_612_000), Some(2_610_000), Product::Nrml)).await;
    assert_eq!(h.order(&id).status, "TRIGGER PENDING");
    h.advance(300);
    // The price jumped through the trigger and past the limit between drains.
    let d = h.tick(FUT_TOKEN, 2_620_000, 2_619_500, 2_620_500, Some((2_600_000, 2_620_000)));
    h.engine.on_ticks(d).await;
    let o = h.order(&id);
    assert_eq!((o.status.as_str(), o.filled_quantity), ("OPEN", 0), "gap past the limit: triggered, not filled");
    // The price comes back under the limit: the triggered order fills.
    h.advance(500);
    let d = h.tick(FUT_TOKEN, 2_611_000, 2_610_500, 2_611_500, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).average_price_paise, Some(2_611_500));

    // SL-M SELL triggered only by the window minimum (the current LTP is back above).
    let id2 = h.place(fut(Action::Sell, 65, PriceType::SlM, None, Some(2_600_000), Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_605_000, 2_604_500, 2_605_500, Some((2_599_000, 2_611_000)));
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id2).average_price_paise, Some(2_604_500));
}

#[tokio::test]
async fn stale_prices_never_fill() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.advance(10_001);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "OPEN");
}

#[tokio::test]
async fn netting_realised_pnl_reversal_and_margin_release() {
    let mut h = Harness::new().await;
    h.margin.total.store(30_000_000, Ordering::SeqCst);
    h.place(fut(Action::Buy, 130, PriceType::Market, None, None, Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_600_000, 2_600_000, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.position(FUT, "NRML").unwrap().margin_blocked_paise, 30_000_000);

    // Reduce half: no margin call, half the block released, realised booked.
    let calls = h.margin.calls.load(Ordering::SeqCst);
    let sell = h.place(fut(Action::Sell, 65, PriceType::Limit, Some(2_610_000), None, Product::Nrml)).await;
    assert_eq!(h.margin.calls.load(Ordering::SeqCst), calls, "a reducing order needs no margin call");
    assert_eq!(h.order(&sell).margin_blocked_paise, 0);
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_610_000, 2_610_000, 2_610_500, None);
    h.engine.on_ticks(d).await;
    let p = h.position(FUT, "NRML").unwrap();
    assert_eq!((p.net_qty(), p.realised_paise, p.margin_blocked_paise), (65, 65 * 10_000, 15_000_000));
    let acc = h.account();
    assert_eq!((acc.realised_total_paise, acc.used_margin_paise), (650_000, 15_000_000));

    // Reverse: sell 130 from +65. The margin call covers only the 65 that
    // open a short; Kite blocks 20,000,000 for them. The closing half releases
    // the old block, the opening half takes the whole order block.
    h.margin.total.store(20_000_000, Ordering::SeqCst);
    h.place(fut(Action::Sell, 130, PriceType::Market, None, None, Product::Nrml)).await;
    assert_eq!(h.margin.last_qty.load(Ordering::SeqCst), 65);
    assert_eq!(h.account().used_margin_paise, 35_000_000);
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_590_000, 2_590_000, 2_590_500, None);
    h.engine.on_ticks(d).await;
    let p = h.position(FUT, "NRML").unwrap();
    assert_eq!(p.net_qty(), -65);
    // Realised on the closing 65: (25,900 - 26,000) per unit.
    assert_eq!(p.realised_paise, 650_000 - 65 * 10_000);
    assert_eq!(p.margin_blocked_paise, 20_000_000);
    let acc = h.account();
    assert_eq!((acc.realised_total_paise, acc.used_margin_paise), (0, 20_000_000));
    assert_eq!(p.state().average_open_price(), Some(2_590_000));

    // Funds identity with an unrealised loss of 65 * 100 paise at LTP 25,901.
    h.tick(FUT_TOKEN, 2_590_100, 2_590_000, 2_590_200, None);
    let view = h.engine.account().await.unwrap();
    assert_eq!(view.unrealised_paise, -6_500);
    assert_eq!(view.available_paise, CAPITAL + 0 - 20_000_000 - 6_500);
    match h.engine.book(BookView::Funds).await.unwrap() {
        BookData::Funds(f) => {
            let seg = f.equity.unwrap();
            assert_eq!(seg.available_margin_paise, Some(view.available_paise));
            assert_eq!(seg.m2m_realised_paise, Some(0));
            assert_eq!(f.paper.unwrap().available_paise, view.available_paise);
        }
        other => panic!("unexpected {other:?}"),
    }
    match h.engine.book(BookView::Positions).await.unwrap() {
        BookData::Positions(rows) => {
            assert_eq!(rows[0].key, "paper:NFO:NIFTY29DEC26FUT:NRML");
            assert_eq!(rows[0].unrealised_paise, Some(-6_500));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn cancel_releases_the_block_and_rejections_are_stored() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_500_000), None, Product::Nrml)).await;
    assert_eq!(h.account().used_margin_paise, 15_000_000);
    h.engine.cancel(id.clone()).await.unwrap();
    let o = h.order(&id);
    assert_eq!((o.status.as_str(), o.margin_blocked_paise), ("CANCELLED", 0));
    assert_eq!(h.account().used_margin_paise, 0);
    // A second cancel is refused, the order stays as it is.
    let again = h.engine.cancel(id.clone()).await.unwrap();
    assert_eq!(again.outcome, PlaceOutcome::Rejected);

    // Not enough funds: stored as REJECTED with the reason.
    h.margin.total.store(CAPITAL + 1, Ordering::SeqCst);
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert_eq!(r.error_type.as_deref(), Some("PaperRejected"));
    let o = h.order(r.order_id.as_deref().unwrap());
    assert_eq!(o.status, "REJECTED");
    assert!(o.status_message.unwrap().contains("Not enough paper funds"));

    // Kite margin failure rejects too.
    h.margin.total.store(-1, Ordering::SeqCst);
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);

    // Lot size validation.
    h.margin.total.store(1, Ordering::SeqCst);
    let r = h.engine.place(fut(Action::Buy, 10, PriceType::Market, None, None, Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert!(h.engine.working().next().is_none());
}

#[tokio::test]
async fn closed_market_and_trigger_side_are_rejected() {
    let mut h = Harness::at(ist_ms(2026, 12, 10, 8, 0, 0)).await;
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    h.clock.set(ist_ms(2026, 12, 10, 10, 0, 0));
    h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    // A BUY stop with its trigger below the last price would fire at once.
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::SlM, None, Some(2_590_000), Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
}

#[tokio::test]
async fn modify_resets_eligibility_and_stops_at_25() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_500_000), None, Product::Nrml)).await;
    for i in 0..25 {
        let r = h
            .engine
            .modify(id.clone(), OrderChanges { price_paise: Some(2_500_000 + 5 * (i + 1)), ..OrderChanges::default() })
            .await
            .unwrap();
        assert_eq!(r.outcome, PlaceOutcome::Accepted);
    }
    let before = h.order(&id);
    assert_eq!(before.modify_count, 25);
    let r = h.engine.modify(id.clone(), OrderChanges { price_paise: Some(2_400_000), ..OrderChanges::default() }).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert_eq!(h.order(&id), before);
}

#[tokio::test]
async fn squareoff_is_idempotent() {
    let mut h = Harness::new().await;
    h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Mis)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.engine.on_ticks(d).await;
    let pending = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_500_000), None, Product::Mis)).await;

    h.clock.set(ist_ms(2026, 12, 10, 15, 20, 0));
    h.engine.on_timer().await;
    assert_eq!(h.order(&pending).status, "CANCELLED");
    let working: Vec<_> = h.engine.working().cloned().collect();
    assert_eq!(working.len(), 1);
    assert_eq!(working[0].tag.as_deref(), Some(SQUAREOFF_TAG));
    assert_eq!((working[0].action.as_str(), working[0].quantity, working[0].price_type.as_str()), ("SELL", 65, "MARKET"));

    // The timer firing again and a direct second run change nothing.
    h.engine.on_timer().await;
    assert_eq!(h.engine.square_off("NFO").await.unwrap(), (0, 0));
    assert_eq!(h.engine.working().count(), 1);

    // The square-off order fills and the position is flat.
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_601_000, 2_600_500, 2_601_500, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.position(FUT, "MIS").unwrap().net_qty(), 0);
    assert_eq!(h.engine.square_off("NFO").await.unwrap(), (0, 0));
    assert_eq!(h.account().used_margin_paise, 0);
}

#[tokio::test]
async fn timers_and_day_rollover_through_the_engine() {
    let mut h = Harness::new().await;
    // Next timer from 10:00 is the 15:20 square-off.
    assert_eq!(h.engine.next_timer_ms(h.now()), ist_ms(2026, 12, 10, 15, 20, 0));
    // After 23:45 the next one is 06:00 the next day.
    assert_eq!(h.engine.next_timer_ms(ist_ms(2026, 12, 10, 23, 50, 0)), ist_ms(2026, 12, 11, 6, 0, 0));

    // CNC buy fills, the day rolls over, the holding is sold in part.
    let buy = h.place(eq(Action::Buy, 10, PriceType::Limit, Some(80_000), Product::Cnc)).await;
    assert_eq!(h.order(&buy).margin_blocked_paise, 800_000);
    let stale = h.place(eq(Action::Buy, 1, PriceType::Limit, Some(70_000), Product::Cnc)).await;
    h.advance(300);
    let d = h.tick(EQ_TOKEN, 80_000, 79_950, 80_000, None);
    h.engine.on_ticks(d).await;

    h.clock.set(ist_ms(2026, 12, 11, 9, 30, 0));
    h.engine.on_timer().await;
    assert_eq!(h.order(&stale).status, "CANCELLED");
    assert!(h.engine.working().next().is_none());
    let hold = h.db.read_blocking(|c| store::holdings(c, 1)).unwrap();
    assert_eq!((hold[0].quantity, hold[0].cost_paise), (10, 800_000));
    assert_eq!(h.account().used_margin_paise, 800_000);
    assert_eq!(h.account().current_trading_day, "2026-12-11");

    // Selling more than held is refused.
    let r = h.engine.place(eq(Action::Sell, 11, PriceType::Market, None, Product::Cnc)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    let sell = h.place(eq(Action::Sell, 4, PriceType::Market, None, Product::Cnc)).await;
    assert!(sell.starts_with("PAPER-20261211-"));
    h.advance(300);
    let d = h.tick(EQ_TOKEN, 85_000, 85_000, 85_050, None);
    h.engine.on_ticks(d).await;
    let hold = h.db.read_blocking(|c| store::holdings(c, 1)).unwrap();
    assert_eq!((hold[0].quantity, hold[0].cost_paise), (6, 480_000));
    let acc = h.account();
    assert_eq!((acc.realised_total_paise, acc.used_margin_paise), (4 * 5_000, 480_000));
    // Rollover again on the same day: nothing to do.
    h.engine.ensure_day().await.unwrap();
    assert_eq!(h.account(), acc);
}

#[tokio::test]
async fn reset_starts_a_new_epoch() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_500_000), None, Product::Nrml)).await;
    let mut events = h.bus.subscribe();
    let view = h.engine.reset(500_000_000).await.unwrap();
    assert_eq!((view.account_epoch, view.capital_paise, view.available_paise), (2, 500_000_000, 500_000_000));
    assert_eq!(h.order(&id).status, "CANCELLED");
    assert!(h.engine.working().next().is_none());
    assert!(h.feed.watched.lock().is_empty());
    match h.engine.book(BookView::Orders).await.unwrap() {
        BookData::Orders(rows) => assert!(rows.is_empty()),
        other => panic!("unexpected {other:?}"),
    }
    let seen: Vec<AppEvent> = std::iter::from_fn(|| events.try_recv().ok()).map(|e| e.event.clone()).collect();
    assert!(seen.iter().any(|e| matches!(e, AppEvent::PaperAccountReset { epoch: 2, .. })));
    assert!(seen.iter().any(|e| matches!(e, AppEvent::PaperCommitted { views } if views.len() == 5)));
    assert!(h.engine.reset(0).await.is_err());
}

#[tokio::test]
async fn an_exit_goes_through_when_the_account_is_under_water() {
    let mut h = Harness::new().await;
    h.engine.reset(20_000_000).await.unwrap();
    h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_600_000, 2_600_000, None);
    h.engine.on_ticks(d).await;
    // The price falls 1,000 rupees: unrealised -65,000.00 and available below zero.
    h.advance(1_000);
    h.tick(FUT_TOKEN, 2_500_000, 2_500_000, 2_500_000, None);
    assert!(h.engine.account().await.unwrap().available_paise < 0);
    // Closing needs no margin, so it is accepted and fills.
    let close = h.place(fut(Action::Sell, 65, PriceType::Market, None, None, Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_500_000, 2_500_000, 2_500_000, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&close).status, "COMPLETE");
    assert_eq!(h.position(FUT, "NRML").unwrap().net_qty(), 0);
    // A fresh opening order is still refused for funds.
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
}

#[tokio::test]
async fn two_reducing_orders_cannot_open_a_position_without_margin() {
    let mut h = Harness::new().await;
    h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_600_000, 2_600_000, None);
    h.engine.on_ticks(d).await;
    let calls = h.margin.calls.load(Ordering::SeqCst);
    let first = h.place(fut(Action::Sell, 65, PriceType::Limit, Some(2_700_000), None, Product::Nrml)).await;
    assert_eq!(h.order(&first).margin_blocked_paise, 0);
    assert_eq!(h.margin.calls.load(Ordering::SeqCst), calls);
    // The second SELL 65 would open a short once the first fills: it is margined.
    let second = h.place(fut(Action::Sell, 65, PriceType::Limit, Some(2_700_000), None, Product::Nrml)).await;
    assert_eq!(h.margin.calls.load(Ordering::SeqCst), calls + 1);
    assert_eq!(h.margin.last_qty.load(Ordering::SeqCst), 65);
    assert_eq!(h.order(&second).margin_blocked_paise, 15_000_000);
    // Both fill: the short carries the margin.
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_700_000, 2_700_000, 2_700_500, None);
    h.engine.on_ticks(d).await;
    let p = h.position(FUT, "NRML").unwrap();
    assert_eq!((p.net_qty(), p.margin_blocked_paise), (-65, 15_000_000));
    assert_eq!(h.account().used_margin_paise, 15_000_000);
}

#[tokio::test]
async fn latency_counts_from_acceptance_after_a_slow_margin_call() {
    let mut h = Harness::new().await;
    h.margin.delay_ms.store(800, Ordering::SeqCst);
    let placed_at = h.now();
    let id = h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    let o = h.order(&id);
    assert_eq!(o.created_at_ms, placed_at + 800);
    assert_eq!(o.eligible_at_ms, placed_at + 800 + 250);
    // The engine asks the actor to reset the token's tick window.
    assert_eq!(h.engine.take_window_resets(), vec![FUT_TOKEN]);
    // A tick right at acceptance does not fill.
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "OPEN");
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_599_500, 2_600_500, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "COMPLETE");
}

#[tokio::test]
async fn mis_cannot_open_after_square_off_time_but_can_reduce() {
    let mut h = Harness::new().await;
    h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Mis)).await;
    h.advance(300);
    let d = h.tick(FUT_TOKEN, 2_600_000, 2_600_000, 2_600_000, None);
    h.engine.on_ticks(d).await;
    // 15:25 IST, after the 15:20 square-off but before the 15:30 close. The
    // square-off timer has not run (the app may have been busy).
    h.clock.set(ist_ms(2026, 12, 10, 15, 25, 0));
    h.tick(FUT_TOKEN, 2_600_000, 2_600_000, 2_600_000, None);
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Mis)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert!(r.message.unwrap().contains("after square-off time (15:20 IST)"));
    // NRML is fine, and so is a MIS order that only reduces.
    h.place(fut(Action::Buy, 65, PriceType::Market, None, None, Product::Nrml)).await;
    h.place(fut(Action::Sell, 65, PriceType::Market, None, None, Product::Mis)).await;
}

#[tokio::test]
async fn stop_loss_needs_a_fresh_price_to_check_the_trigger() {
    let mut h = Harness::new().await;
    let r = h.engine.place(fut(Action::Buy, 65, PriceType::SlM, None, Some(2_590_000), Product::Nrml)).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert!(r.message.unwrap().contains("no fresh price"));
}

#[tokio::test]
async fn resting_orders_do_not_fill_after_the_close() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_500_000), None, Product::Nrml)).await;
    h.clock.set(ist_ms(2026, 12, 10, 15, 45, 0));
    let d = h.tick(FUT_TOKEN, 2_490_000, 2_489_500, 2_490_000, None);
    h.engine.on_ticks(d).await;
    assert_eq!(h.order(&id).status, "OPEN");
}

#[tokio::test]
async fn mcx_contracts_without_a_multiplier_are_refused() {
    let mut h = Harness::new().await;
    let req = OrderRequest {
        symbol: COPPER.into(),
        exchange: "MCX".into(),
        action: Action::Buy,
        quantity: 1,
        price_type: PriceType::Limit,
        product: Product::Nrml,
        price_paise: Some(90_000),
        trigger_price_paise: None,
    };
    let r = h.engine.place(req).await.unwrap();
    assert_eq!(r.outcome, PlaceOutcome::Rejected);
    assert!(r.message.unwrap().contains("multiplier of COPPER is not set"));
}

#[tokio::test]
async fn a_second_engine_cannot_fill_an_order_twice() {
    let mut h = Harness::new().await;
    let id = h.place(fut(Action::Buy, 65, PriceType::Limit, Some(2_600_000), None, Product::Nrml)).await;
    // A second engine on the same database (for example a second app instance)
    // loads the same working order.
    let shared: SharedClock = h.clock.clone();
    let deps = EngineDeps {
        db: h.db.clone(),
        bus: h.bus.clone(),
        clock: shared,
        journal: Journal::new(h.db.clone(), h.bus.clone()),
        index: Arc::new(ArcSwap::from_pointee(InstrumentIndex::build(
            vec![record(FUT, "NFO", FUT_TOKEN, 65, "NFO-FUT")],
            1,
        ))),
        margin: h.margin.clone(),
    };
    let mut other = PaperEngine::load(deps).await.unwrap();
    assert_eq!(other.working().count(), 1);
    h.engine.fill(&id, 2_600_000).await.unwrap();
    assert!(other.fill(&id, 2_600_000).await.is_err());
    let trades = h.db.read_blocking(|c| store::trades_for_day(c, 1, "2026-12-10")).unwrap();
    assert_eq!(trades.len(), 1);
    assert_eq!(h.position(FUT, "NRML").unwrap().net_qty(), 65);
}
