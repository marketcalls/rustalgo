//! PaperExchange core (owner: AGENT STREAM). Spec section 9.
//!
//! `PaperEngine` holds the in-memory working set and does every paper state
//! change as one SQLite transaction (order, trade, position, account, ledger,
//! journal row); events are published only after the commit:
//! `OrderUpdate` per changed order, then `PaperCommitted { views }` (books
//! re-read the PAPER views), then `journal:appended` for the journal rows.
//!
//! The engine is driven by the actor in `paper/mod.rs` (commands, tick drains,
//! one-shot timers, bus events). It never polls: fills are evaluated only when
//! a tick for a token with working orders is drained.
//!
//! External effects are behind two small traits so the engine can be tested
//! without Tauri: [`MarginSource`] (Kite `POST /margins/orders`, one call per
//! order) and [`PaperFeed`] (subscriptions with owner `PaperOrder` and the
//! latest prices).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use chrono::{Duration as ChronoDuration, NaiveDate, NaiveTime};
use futures_util::future::BoxFuture;
use rusqlite::Connection;

use crate::books::live::position_key;
use crate::clock::{
    format_date, format_date_compact, ist_date, ist_date_time_ms, ist_from_ms, next_6am_ist_after, parse_date,
    SharedClock,
};
use crate::db::journal::{self, Journal, JournalRecord};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventBus};
use crate::kite::instruments::contract_multiplier;
use crate::kite::rest::KiteMarginOrderParams;
use crate::market::latest::{Drained, Slot, STALE_AFTER_MS};
use crate::money::{self, Paise};
use crate::orders::{merge_changes, validate_order, ValidatedOrder};
use crate::symbols::{IndexHandle, InstrumentIndex, InstrumentRecord};
use crate::types::{
    Action, BookData, BookView, FundsSegmentView, FundsView, HoldingRow, InstrumentRef, JournalEntry, Mode,
    OrderChanges, OrderRequest, OrderRow, OrderUpdateView, PaperAccountView, PlaceOutcome, PlaceResult,
    PositionRow, PriceType, Product, Severity, TradeRow,
};

use super::fill::{evaluate, FillDecision, FillQuote, WorkingOrder};
use super::funds::{self, CHARGES_NOTE};
use super::rollover::{rollover, squareoff_time, LastPrices, SQUAREOFF_EXCHANGES};
use super::store::{self, AccountRow, HoldingDbRow, PaperConfig, PaperOrderRow, PositionDbRow, TradeDbRow};
use super::validate::{closed_reason, is_market_open, trigger_side_problem, MAX_MODIFICATIONS};

/// Tag on orders created by the MIS square-off.
pub const SQUAREOFF_TAG: &str = "MIS-SQUAREOFF";

/// `error_type` on paper rejections.
pub const PAPER_REJECTED: &str = "PaperRejected";

/// Kite `POST /margins/orders` for one order, returning `total` in paise.
pub trait MarginSource: Send + Sync {
    fn order_margin(&self, params: KiteMarginOrderParams) -> BoxFuture<'static, Result<Paise, String>>;
}

/// Market data as the engine needs it.
pub trait PaperFeed: Send + Sync {
    /// Subscribe the order's instrument in full mode (owner `PaperOrder(id)`).
    fn watch(&self, order_id: &str, instrument: InstrumentRef);
    /// Release the order's subscription.
    fn unwatch(&self, order_id: &str);
    /// Latest merged values for a token.
    fn slot(&self, token: u32) -> Option<Slot>;
}

/// Everything the engine needs.
#[derive(Clone)]
pub struct EngineDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub journal: Journal,
    pub index: IndexHandle,
    pub margin: Arc<dyn MarginSource>,
}

/// What one committed change publishes.
#[derive(Debug, Default)]
struct Committed {
    updates: Vec<OrderUpdateView>,
    events: Vec<AppEvent>,
    views: BTreeSet<BookView>,
    journal: Vec<JournalEntry>,
}

/// Result of one fill transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct FillResult {
    pub order: PaperOrderRow,
    pub trade: TradeDbRow,
    pub realised_paise: Paise,
    pub holdings_changed: bool,
    pub journal: JournalEntry,
}

/// The paper engine state. Owned by one actor task.
pub struct PaperEngine {
    d: EngineDeps,
    feed: Option<Arc<dyn PaperFeed>>,
    working: BTreeMap<String, PaperOrderRow>,
    config: PaperConfig,
    epoch: i64,
    day: NaiveDate,
    squared_off: HashSet<(NaiveDate, &'static str)>,
    /// Tokens of orders accepted or modified since the actor last asked: the
    /// actor resets their tick windows so earlier prices cannot trigger them.
    window_resets: Vec<u32>,
}

/// Margin to block for an order and how much of it opens new exposure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MarginNeed {
    block: Paise,
    /// Quantity that opens or adds exposure (0 for an order that only reduces).
    opening: i64,
}

fn order_update(o: &PaperOrderRow) -> OrderUpdateView {
    OrderUpdateView {
        mode: Mode::Paper,
        order_id: o.order_id.clone(),
        tag: o.tag.clone(),
        symbol: o.symbol.clone(),
        exchange: o.exchange.clone(),
        action: o.action(),
        quantity: o.quantity,
        filled_quantity: o.filled_quantity,
        average_price_paise: o.average_price_paise,
        status: o.status.clone(),
        status_message: o.status_message.clone(),
        at_ms: o.updated_at_ms,
    }
}

fn rupees(p: Paise) -> String {
    money::paise_to_rupee_string(p)
}

fn rejected(order_id: Option<String>, message: impl Into<String>) -> PlaceResult {
    PlaceResult {
        outcome: PlaceOutcome::Rejected,
        order_id,
        tag: String::new(),
        message: Some(message.into()),
        error_type: Some(PAPER_REJECTED.into()),
    }
}

fn accepted(order_id: &str, message: &str) -> PlaceResult {
    PlaceResult {
        outcome: PlaceOutcome::Accepted,
        order_id: Some(order_id.to_string()),
        tag: String::new(),
        message: Some(message.to_string()),
        error_type: None,
    }
}

/// Builds the market view for the fill rules. Depth counts only when the slot
/// was updated within the freshness limit.
pub fn quote_from_slot(slot: &Slot, window: Option<(Paise, Paise)>, now_ms: i64) -> FillQuote {
    let depth_fresh = slot.depth.is_some() && now_ms - slot.received_at_ms <= STALE_AFTER_MS;
    FillQuote {
        ltp_paise: slot.ltp_paise,
        best_bid_paise: if depth_fresh { slot.best_bid() } else { None },
        best_ask_paise: if depth_fresh { slot.best_ask() } else { None },
        window,
        ltp_at_ms: slot.ltp_at_ms,
    }
}

fn status_after_trigger_reset(pt: PriceType) -> &'static str {
    if pt.needs_trigger() {
        "TRIGGER PENDING"
    } else {
        "OPEN"
    }
}

/// One fill as a single transaction: order COMPLETE, trade row, position
/// netting with margin moved and released, holdings for CNC sells beyond the
/// day's long quantity, realised P&L into the account and the ledger, used
/// margin recomputed, a journal row.
pub fn apply_fill_tx(
    tx: &Connection,
    order: &PaperOrderRow,
    price: Paise,
    now_ms: i64,
    underlying: Option<&str>,
    day: NaiveDate,
) -> AppResult<FillResult> {
    let epoch = order.account_epoch;
    let action = order.action();
    let qty = order.quantity;
    let day_text = format_date(day);
    let mut pos = match store::load_position(tx, epoch, &order.exchange, &order.symbol, &order.product)? {
        Some(p) => p,
        None => PositionDbRow {
            account_epoch: epoch,
            symbol: order.symbol.clone(),
            exchange: order.exchange.clone(),
            product: order.product.clone(),
            token: order.token,
            multiplier: contract_multiplier(tx, &order.exchange, underlying)?.0,
            buy_qty: 0,
            sell_qty: 0,
            buy_value_paise: 0,
            sell_value_paise: 0,
            overnight_qty: 0,
            realised_paise: 0,
            margin_blocked_paise: 0,
            last_price_paise: None,
            trading_day: day_text.clone(),
            updated_at_ms: now_ms,
        },
    };

    // A CNC sell first reduces the day's long quantity, then the holding.
    let (from_pos, from_hold) = if order.product == "CNC" && action == Action::Sell {
        let long = pos.net_qty().max(0);
        (qty.min(long), qty - qty.min(long))
    } else {
        (qty, 0)
    };

    let mut realised: Paise = 0;
    if from_pos > 0 {
        let prev_net = pos.net_qty();
        let mut st = pos.state();
        let eff = st.apply_fill(action, from_pos, price);
        let mut margin = pos.margin_blocked_paise;
        margin -= funds::release_pro_rata(margin, eff.closed_qty, prev_net.abs());
        let opened = from_pos - eff.closed_qty;
        if opened > 0 {
            // The order's block was worked out for the quantity that opens
            // exposure (the reducing part needs none), so all of it moves to
            // the position.
            margin += order.margin_blocked_paise;
        }
        pos.set_state(&st);
        pos.margin_blocked_paise = margin;
        pos.token = order.token;
        pos.last_price_paise = Some(price);
        pos.trading_day = day_text.clone();
        pos.updated_at_ms = now_ms;
        store::upsert_position(tx, &pos)?;
        realised += eff.realised_delta_paise;
    }
    let mut holdings_changed = false;
    if from_hold > 0 {
        let mut h = store::load_holding(tx, epoch, &order.exchange, &order.symbol)?.ok_or_else(|| {
            AppError::internal(format!("Paper holding of {} is missing for a CNC sell.", order.symbol))
        })?;
        let sold = from_hold.min(h.quantity);
        let portion = if sold >= h.quantity {
            h.cost_paise
        } else {
            money::mul_div_round(h.cost_paise, sold, h.quantity).unwrap_or(h.cost_paise)
        };
        realised += sold * price - portion;
        h.quantity -= sold;
        h.cost_paise -= portion;
        h.last_price_paise = Some(price);
        h.updated_at_ms = now_ms;
        store::save_holding(tx, &h)?;
        holdings_changed = true;
    }

    let mut done = order.clone();
    done.status = "COMPLETE".into();
    done.status_message = None;
    done.filled_quantity = qty;
    done.average_price_paise = Some(price);
    done.margin_blocked_paise = 0;
    done.updated_at_ms = now_ms;
    store::update_working_order(tx, &done)?;

    let trade = TradeDbRow {
        trade_id: store::next_trade_id(tx, &format_date_compact(day))?,
        order_id: done.order_id.clone(),
        account_epoch: epoch,
        trading_day: day_text,
        symbol: done.symbol.clone(),
        exchange: done.exchange.clone(),
        action: done.action.clone(),
        quantity: qty,
        price_paise: price,
        product: done.product.clone(),
        filled_at_ms: now_ms,
    };
    store::insert_trade(tx, &trade)?;

    if realised != 0 {
        store::add_realised(tx, realised, now_ms)?;
        store::ledger(tx, epoch, now_ms, "realised", realised, Some(&done.order_id), None)?;
    }
    store::refresh_used_margin(tx, epoch, now_ms)?;

    let rec = JournalRecord::new(
        Some(Mode::Paper),
        "PaperFill",
        Severity::Info,
        "paper",
        format!(
            "Paper {} {} {} {} filled at {}.",
            done.action,
            qty,
            done.symbol,
            done.exchange,
            rupees(price)
        ),
    )
    .with_payload(serde_json::json!({
        "orderId": done.order_id, "tradeId": trade.trade_id, "pricePaise": price,
        "quantity": qty, "realisedPaise": realised,
    }));
    let journal = journal::insert(tx, now_ms, &rec)?;
    Ok(FillResult { order: done, trade, realised_paise: realised, holdings_changed, journal })
}

impl PaperEngine {
    /// Loads the account, config and working orders and runs the day
    /// rollover if the trading day changed while the app was closed.
    pub async fn load(d: EngineDeps) -> AppResult<PaperEngine> {
        let (acc, config, working) = d
            .db
            .read(|c| {
                let acc = store::load_account(c)?;
                let cfg = store::load_config(c)?;
                let working = store::load_working_orders(c, acc.account_epoch)?;
                Ok((acc, cfg, working))
            })
            .await?;
        let today = d.clock.today_ist();
        let day = parse_date(&acc.current_trading_day).unwrap_or(today);
        let mut engine = PaperEngine {
            d,
            feed: None,
            working: working.into_iter().map(|o| (o.order_id.clone(), o)).collect(),
            config,
            epoch: acc.account_epoch,
            day,
            squared_off: HashSet::new(),
            window_resets: Vec::new(),
        };
        engine.ensure_day().await?;
        Ok(engine)
    }

    /// Attaches the market feed and subscribes every working order.
    pub fn attach_feed(&mut self, feed: Arc<dyn PaperFeed>) {
        for o in self.working.values() {
            feed.watch(&o.order_id, InstrumentRef { symbol: o.symbol.clone(), exchange: o.exchange.clone() });
        }
        self.feed = Some(feed);
    }

    /// Tokens whose tick window must be reset (orders accepted or modified
    /// since the last call). Called by the actor after each command.
    pub fn take_window_resets(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.window_resets)
    }

    /// Working orders (read only, for diagnostics and tests).
    pub fn working(&self) -> impl Iterator<Item = &PaperOrderRow> {
        self.working.values()
    }

    pub fn config(&self) -> PaperConfig {
        self.config
    }

    fn now(&self) -> i64 {
        self.d.clock.now_utc_ms()
    }

    fn index(&self) -> Arc<InstrumentIndex> {
        self.d.index.load_full()
    }

    fn watch(&self, o: &PaperOrderRow) {
        if let Some(f) = &self.feed {
            f.watch(&o.order_id, InstrumentRef { symbol: o.symbol.clone(), exchange: o.exchange.clone() });
        }
    }

    fn unwatch(&self, order_id: &str) {
        if let Some(f) = &self.feed {
            f.unwatch(order_id);
        }
    }

    fn slot(&self, token: u32) -> Option<Slot> {
        self.feed.as_ref().and_then(|f| f.slot(token))
    }

    /// Latest known LTP for a token (any age), else the stored fallback.
    fn ltp_or(&self, token: u32, fallback: Option<Paise>) -> Option<Paise> {
        self.slot(token).map(|s| s.ltp_paise).filter(|p| *p > 0).or(fallback)
    }

    /// A fresh quote for a token, or `None` when there is no fresh price.
    fn fresh_quote(&self, token: u32, now_ms: i64) -> Option<FillQuote> {
        let slot = self.slot(token)?;
        (!slot.is_stale(now_ms)).then(|| quote_from_slot(&slot, None, now_ms))
    }

    fn publish(&self, c: Committed) {
        for u in c.updates {
            self.d.bus.publish(Some(Mode::Paper), AppEvent::OrderUpdate(u));
        }
        for e in c.events {
            self.d.bus.publish(Some(Mode::Paper), e);
        }
        if !c.views.is_empty() {
            self.d.bus.publish(Some(Mode::Paper), AppEvent::PaperCommitted { views: c.views.into_iter().collect() });
        }
        for j in c.journal {
            self.d.journal.announce(j);
        }
    }

    // -----------------------------------------------------------------------
    // Day boundary and timers
    // -----------------------------------------------------------------------

    /// Runs the day rollover when the IST date moved past the account's
    /// trading day. Cheap when nothing changed.
    pub async fn ensure_day(&mut self) -> AppResult<()> {
        let today = self.d.clock.today_ist();
        if today <= self.day {
            return Ok(());
        }
        let now = self.now();
        // Latest streamed prices settle expired derivatives and leftover MIS positions.
        let epoch = self.epoch;
        let open = self.d.db.read(move |c| store::positions(c, epoch)).await?;
        let prices: LastPrices = open
            .iter()
            .filter(|p| p.net_qty() != 0)
            .filter_map(|p| self.ltp_or(p.token, None).map(|ltp| ((p.exchange.clone(), p.symbol.clone()), ltp)))
            .collect();
        let (report, entry) = self
            .d
            .db
            .write(move |tx| {
                let r = rollover(tx, today, now, &prices)?;
                let entry = if r.ran {
                    let rec = JournalRecord::new(
                        Some(Mode::Paper),
                        "PaperDayRolledOver",
                        Severity::Info,
                        "paper",
                        format!(
                            "Paper day rolled over from {} to {}: {} orders expired, {} CNC positions moved to holdings, {} positions carried, {} expired or MIS positions settled at the last price (realised {}).",
                            r.from_day, r.to_day, r.cancelled_orders, r.holdings_moved, r.positions_carried,
                            r.positions_settled, rupees(r.settled_realised_paise)
                        ),
                    )
                    .with_payload(serde_json::json!({
                        "fromDay": r.from_day, "toDay": r.to_day, "cancelledOrders": r.cancelled_orders,
                        "holdingsMoved": r.holdings_moved, "positionsCarried": r.positions_carried,
                        "positionsSettled": r.positions_settled, "settledRealisedPaise": r.settled_realised_paise,
                    }));
                    Some(journal::insert(tx, now, &rec)?)
                } else {
                    None
                };
                Ok((r, entry))
            })
            .await?;
        self.day = today;
        let today_text = format_date(today);
        let expired: Vec<String> =
            self.working.values().filter(|o| o.trading_day < today_text).map(|o| o.order_id.clone()).collect();
        let mut c = Committed::default();
        for id in expired {
            if let Some(mut o) = self.working.remove(&id) {
                self.unwatch(&id);
                o.status = "CANCELLED".into();
                o.status_message = Some(super::rollover::EXPIRED_MESSAGE.into());
                o.margin_blocked_paise = 0;
                o.updated_at_ms = now;
                c.updates.push(order_update(&o));
            }
        }
        if report.ran {
            c.events.push(AppEvent::PaperDayRolledOver { from_day: report.from_day, to_day: report.to_day });
            c.views.extend(BookView::ALL);
            c.journal.extend(entry);
        }
        self.publish(c);
        Ok(())
    }

    /// The next scheduled moment (UTC ms): the 06:00 IST rollover or the next
    /// MIS square-off of any exchange.
    pub fn next_timer_ms(&self, now_ms: i64) -> i64 {
        let mut best = next_6am_ist_after(now_ms);
        let today = ist_date(now_ms);
        for k in 0..5 {
            let date = today + ChronoDuration::days(k);
            for exch in SQUAREOFF_EXCHANGES {
                if let Some(t) = squareoff_time(exch, date) {
                    let ms = ist_date_time_ms(date, t);
                    if ms > now_ms && ms < best {
                        best = ms;
                    }
                }
            }
        }
        best
    }

    /// A one-shot timer fired (or the actor started): roll the day over if
    /// needed and run every square-off whose time has come today. A square-off
    /// found due after its market closed (the app was not running) is only
    /// marked done.
    pub async fn on_timer(&mut self) {
        if let Err(e) = self.ensure_day().await {
            tracing::warn!(error = %e, "paper rollover failed");
        }
        let now = self.now();
        let today = ist_date(now);
        for exch in SQUAREOFF_EXCHANGES {
            let Some(t) = squareoff_time(exch, today) else { continue };
            if ist_date_time_ms(today, t) > now || !self.squared_off.insert((today, exch)) {
                continue;
            }
            if !is_market_open(exch, ist_from_ms(now)) {
                continue;
            }
            if let Err(e) = self.square_off(exch).await {
                tracing::warn!(exchange = exch, error = %e, "paper MIS square-off failed");
            }
        }
    }

    // -----------------------------------------------------------------------
    // Commands
    // -----------------------------------------------------------------------

    /// Places a paper order: validation (rejections are stored), margin,
    /// funds, then the order is accepted and its token subscribed.
    pub async fn place(&mut self, req: OrderRequest) -> AppResult<PlaceResult> {
        self.ensure_day().await?;
        let now = self.now();
        let index = self.index();
        let inst = index.get(req.exchange.trim(), req.symbol.trim()).cloned();
        if index.is_empty() {
            return Err(AppError::instruments_not_ready());
        }
        let v = match validate_order(&req, inst.as_ref()) {
            Ok(v) => v,
            Err(e) => return self.reject(&req, inst.as_ref(), now, &e.message).await,
        };
        if let Some(reason) = self.market_problem(&v, now, true) {
            return self.reject(&req, inst.as_ref(), now, &reason).await;
        }
        let block = match self.required_margin(&v, None, now).await {
            Ok(need) => need.block,
            Err(reason) => return self.reject(&req, inst.as_ref(), now, &reason).await,
        };
        // Acceptance time: after the margin call, so the latency counts from here.
        let now = self.now();
        let available = self.available_now().await?;
        // An order that blocks nothing (it only reduces) is never refused for
        // funds: an exit must go through even when the account is under water.
        if block > 0 && block > available {
            let reason = format!(
                "Not enough paper funds: this order needs {} and {} is available.",
                rupees(block),
                rupees(available)
            );
            return self.reject(&req, inst.as_ref(), now, &reason).await;
        }

        let r = &v.request;
        let row = PaperOrderRow {
            order_id: String::new(),
            account_epoch: self.epoch,
            trading_day: format_date(self.day),
            tag: None,
            symbol: r.symbol.clone(),
            exchange: r.exchange.clone(),
            token: v.instrument.token,
            action: r.action.as_str().into(),
            quantity: r.quantity,
            filled_quantity: 0,
            average_price_paise: None,
            price_type: r.price_type.as_str().into(),
            product: r.product.as_str().into(),
            price_paise: r.price_paise,
            trigger_paise: r.trigger_price_paise,
            status: status_after_trigger_reset(r.price_type).into(),
            status_message: None,
            margin_blocked_paise: block,
            eligible_at_ms: now + self.config.latency_ms,
            modify_count: 0,
            created_at_ms: now,
            updated_at_ms: now,
        };
        let compact = format_date_compact(self.day);
        let (row, entry) = self
            .d
            .db
            .write(move |tx| {
                let mut row = row;
                row.order_id = store::next_order_id(tx, &compact)?;
                store::insert_order(tx, &row)?;
                if row.margin_blocked_paise > 0 {
                    store::ledger(tx, row.account_epoch, now, "marginBlocked", row.margin_blocked_paise, Some(&row.order_id), None)?;
                }
                store::refresh_used_margin(tx, row.account_epoch, now)?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperOrderAccepted",
                    Severity::Info,
                    "paper",
                    format!(
                        "Paper {} {} {} {} {} accepted as {}.",
                        row.action, row.quantity, row.symbol, row.exchange, row.price_type, row.order_id
                    ),
                )
                .with_payload(serde_json::json!({
                    "orderId": row.order_id, "marginBlockedPaise": row.margin_blocked_paise,
                    "pricePaise": row.price_paise, "triggerPaise": row.trigger_paise,
                }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((row, entry))
            })
            .await?;
        self.watch(&row);
        self.window_resets.push(row.token);
        let id = row.order_id.clone();
        let mut c = Committed::default();
        c.updates.push(order_update(&row));
        c.views.extend([BookView::Orders, BookView::Funds]);
        c.journal.push(entry);
        self.working.insert(id.clone(), row);
        self.publish(c);
        Ok(accepted(&id, "Paper order accepted."))
    }

    /// Market-hours and stop-loss side checks shared by place and modify.
    fn market_problem(&self, v: &ValidatedOrder, now: i64, check_trigger: bool) -> Option<String> {
        let at = ist_from_ms(now);
        if !is_market_open(&v.instrument.exchange, at) {
            return Some(closed_reason(&v.instrument.exchange, at));
        }
        if !check_trigger {
            return None;
        }
        let ltp = self.fresh_quote(v.instrument.token, now).map(|q| q.ltp_paise);
        if ltp.is_none() && v.request.price_type.needs_trigger() {
            return Some(format!(
                "There is no fresh price for {} yet, so the stop-loss trigger cannot be checked against the market. Open it on the dashboard to stream it, then place the order.",
                v.request.symbol
            ));
        }
        trigger_side_problem(v.request.action, v.request.price_type, v.request.trigger_price_paise, ltp)
    }

    /// Refusals for the part of an order that opens exposure: fresh MIS after
    /// the exchange's square-off time, and MCX contracts whose multiplier is
    /// not known (paper P&L would be wrong by the lot factor).
    fn opening_problem(&self, v: &ValidatedOrder, now: i64, multiplier_unknown: bool) -> Option<String> {
        let r = &v.request;
        if r.product == Product::Mis {
            let at = ist_from_ms(now);
            if let Some(t) = squareoff_time(&v.instrument.exchange, at.date_naive()) {
                if at.time() >= t {
                    return Some(format!(
                        "MIS orders cannot be placed after square-off time ({} IST). Use NRML, or place an order that only reduces an open MIS position.",
                        t.format("%H:%M")
                    ));
                }
            }
        }
        if multiplier_unknown {
            return Some(format!(
                "The contract multiplier of {} is not set, so paper P&L for {} would be wrong. Paper trading this MCX contract is not available in Phase 1.",
                v.instrument.name.as_deref().unwrap_or(&v.instrument.symbol),
                v.instrument.symbol
            ));
        }
        None
    }

    /// Margin to block for an order. `exclude` leaves one working order out of
    /// the checks (the order being modified).
    ///
    /// Only the part of the order that opens exposure needs margin. The part
    /// that reduces the open position is capped by the working orders that
    /// already reduce it on the same side, so two reducing orders cannot open
    /// a naked position with no margin. The Kite margin call covers the
    /// opening quantity only.
    async fn required_margin(&self, v: &ValidatedOrder, exclude: Option<&str>, now: i64) -> Result<MarginNeed, String> {
        let r = &v.request;
        let inst = &v.instrument;
        let (epoch, exch, sym, prod) = (self.epoch, r.exchange.clone(), r.symbol.clone(), r.product.as_str().to_string());
        let underlying = inst.name.clone();
        let (pos, hold, multiplier_unknown) = self
            .d
            .db
            .read(move |c| {
                let unknown = exch == "MCX" && contract_multiplier(c, &exch, underlying.as_deref())?.1;
                Ok((store::load_position(c, epoch, &exch, &sym, &prod)?, store::load_holding(c, epoch, &exch, &sym)?, unknown))
            })
            .await
            .map_err(|e| e.message)?;
        let net = pos.as_ref().map(|p| p.net_qty()).unwrap_or(0);
        if r.product == Product::Cnc {
            if r.action == Action::Sell {
                let held = hold.map(|h| h.quantity).unwrap_or(0) + net.max(0);
                let pending: i64 = self
                    .working
                    .values()
                    .filter(|o| {
                        Some(o.order_id.as_str()) != exclude
                            && o.product == "CNC"
                            && o.action == "SELL"
                            && o.symbol == r.symbol
                            && o.exchange == r.exchange
                    })
                    .map(|o| o.quantity)
                    .sum();
                if r.quantity + pending > held {
                    return Err(format!(
                        "You can sell only what you hold. {} on {}: {held} held, {pending} already in open sell orders.",
                        r.symbol, r.exchange
                    ));
                }
                return Ok(MarginNeed { block: 0, opening: 0 });
            }
            let price = match r.price_type {
                PriceType::Limit | PriceType::Sl => r.price_paise,
                PriceType::SlM => r.trigger_price_paise,
                PriceType::Market => {
                    self.fresh_quote(inst.token, now).map(|q| q.best_ask_paise.unwrap_or(q.ltp_paise))
                }
            };
            let Some(p) = price else {
                return Err(format!(
                    "There is no fresh price for {} yet, so the funds for a MARKET CNC order cannot be worked out. Open it on the dashboard to stream it, or use a LIMIT order.",
                    r.symbol
                ));
            };
            let block = p.checked_mul(r.quantity).ok_or_else(|| "The order value is too large.".to_string())?;
            return Ok(MarginNeed { block, opening: r.quantity });
        }
        let reduces_side = (net > 0 && r.action == Action::Sell) || (net < 0 && r.action == Action::Buy);
        let reducible = if reduces_side {
            let pending: i64 = self
                .working
                .values()
                .filter(|o| {
                    Some(o.order_id.as_str()) != exclude
                        && o.product == r.product.as_str()
                        && o.action == r.action.as_str()
                        && o.symbol == r.symbol
                        && o.exchange == r.exchange
                })
                .map(|o| o.quantity)
                .sum();
            (net.abs() - pending).max(0)
        } else {
            0
        };
        let opening = r.quantity - r.quantity.min(reducible);
        if opening == 0 {
            return Ok(MarginNeed { block: 0, opening: 0 });
        }
        if let Some(reason) = self.opening_problem(v, now, multiplier_unknown) {
            return Err(reason);
        }
        let params = KiteMarginOrderParams {
            exchange: inst.brexchange.clone(),
            tradingsymbol: inst.brsymbol.clone(),
            transaction_type: r.action.as_str().into(),
            variety: "regular".into(),
            product: r.product.as_str().into(),
            order_type: r.price_type.as_str().into(),
            quantity: opening,
            price: r.price_paise,
            trigger_price: r.trigger_price_paise,
        };
        match self.d.margin.order_margin(params).await {
            Ok(total) => Ok(MarginNeed { block: total.max(0), opening }),
            Err(msg) => Err(format!("The margin check with Kite failed, so the paper order was not accepted. {msg}")),
        }
    }

    /// Stores a REJECTED order with the reason and returns the rejection.
    async fn reject(
        &mut self,
        req: &OrderRequest,
        inst: Option<&InstrumentRecord>,
        now: i64,
        reason: &str,
    ) -> AppResult<PlaceResult> {
        let row = PaperOrderRow {
            order_id: String::new(),
            account_epoch: self.epoch,
            trading_day: format_date(self.day),
            tag: None,
            symbol: inst.map(|i| i.symbol.clone()).unwrap_or_else(|| req.symbol.trim().to_string()),
            exchange: inst.map(|i| i.exchange.clone()).unwrap_or_else(|| req.exchange.trim().to_string()),
            token: inst.map(|i| i.token).unwrap_or(0),
            action: req.action.as_str().into(),
            quantity: req.quantity,
            filled_quantity: 0,
            average_price_paise: None,
            price_type: req.price_type.as_str().into(),
            product: req.product.as_str().into(),
            price_paise: req.price_paise,
            trigger_paise: req.trigger_price_paise,
            status: "REJECTED".into(),
            status_message: Some(reason.to_string()),
            margin_blocked_paise: 0,
            eligible_at_ms: now,
            modify_count: 0,
            created_at_ms: now,
            updated_at_ms: now,
        };
        let compact = format_date_compact(self.day);
        let (row, entry) = self
            .d
            .db
            .write(move |tx| {
                let mut row = row;
                row.order_id = store::next_order_id(tx, &compact)?;
                store::insert_order(tx, &row)?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperOrderRejected",
                    Severity::Warning,
                    "paper",
                    format!("Paper order {} for {} was rejected: {}", row.order_id, row.symbol, row.status_message.clone().unwrap_or_default()),
                )
                .with_payload(serde_json::json!({ "orderId": row.order_id }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((row, entry))
            })
            .await?;
        let mut c = Committed::default();
        c.updates.push(order_update(&row));
        c.views.insert(BookView::Orders);
        c.journal.push(entry);
        self.publish(c);
        Ok(rejected(Some(row.order_id), reason))
    }

    /// Reply for an order that is not working (or does not exist).
    async fn not_working(&self, order_id: &str) -> AppResult<PlaceResult> {
        let id = order_id.to_string();
        let row = self.d.db.read(move |c| store::get_order(c, &id)).await?;
        match row {
            Some(o) if o.account_epoch == self.epoch => Ok(rejected(
                Some(o.order_id.clone()),
                format!("Paper order {} is {} and can no longer be changed.", o.order_id, o.status),
            )),
            _ => Err(AppError::not_found(format!("There is no paper order {order_id}."))),
        }
    }

    /// Modifies a working order (at most 25 times). A refused modification
    /// leaves the order as it was.
    pub async fn modify(&mut self, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        self.ensure_day().await?;
        let Some(cur) = self.working.get(&order_id).cloned() else {
            return self.not_working(&order_id).await;
        };
        if cur.modify_count >= MAX_MODIFICATIONS {
            return Ok(rejected(
                Some(order_id),
                format!("This order was already modified {MAX_MODIFICATIONS} times. Cancel it and place a new one."),
            ));
        }
        let now = self.now();
        let merged = merge_changes(&cur.request(), &changes);
        let index = self.index();
        let v = match validate_order(&merged, index.get(&cur.exchange, &cur.symbol)) {
            Ok(v) => v,
            Err(e) => return Ok(rejected(Some(order_id), e.message)),
        };
        // An already triggered stop keeps working; only a waiting one has its
        // trigger checked against the last price again.
        let keep_triggered = cur.status == "OPEN" && cur.price_type() == v.request.price_type;
        if let Some(reason) = self.market_problem(&v, now, !keep_triggered) {
            return Ok(rejected(Some(order_id), reason));
        }
        let block = match self.required_margin(&v, Some(&order_id), now).await {
            Ok(need) => need.block,
            Err(reason) => return Ok(rejected(Some(order_id), reason)),
        };
        // The modification takes effect now, after the margin call.
        let now = self.now();
        let available = self.available_now().await? + cur.margin_blocked_paise;
        // A change that does not raise the block (for example a reducing
        // order) is never refused for funds.
        if block > cur.margin_blocked_paise && block > available {
            return Ok(rejected(
                Some(order_id),
                format!("Not enough paper funds: the modified order needs {} and {} is available.", rupees(block), rupees(available)),
            ));
        }
        let r = &v.request;
        let mut row = cur.clone();
        row.quantity = r.quantity;
        row.price_type = r.price_type.as_str().into();
        row.price_paise = r.price_paise;
        row.trigger_paise = r.trigger_price_paise;
        row.status = if keep_triggered { "OPEN".into() } else { status_after_trigger_reset(r.price_type).into() };
        row.margin_blocked_paise = block;
        row.modify_count += 1;
        row.eligible_at_ms = now + self.config.latency_ms;
        row.updated_at_ms = now;
        let (row, entry) = self
            .d
            .db
            .write(move |tx| {
                store::update_working_order(tx, &row)?;
                store::refresh_used_margin(tx, row.account_epoch, now)?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperOrderModified",
                    Severity::Info,
                    "paper",
                    format!("Paper order {} modified: {} {} {}.", row.order_id, row.price_type, row.quantity, row.symbol),
                )
                .with_payload(serde_json::json!({
                    "orderId": row.order_id, "pricePaise": row.price_paise, "triggerPaise": row.trigger_paise,
                    "quantity": row.quantity, "modifyCount": row.modify_count,
                }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((row, entry))
            })
            .await?;
        self.window_resets.push(row.token);
        let mut c = Committed::default();
        c.updates.push(order_update(&row));
        c.views.extend([BookView::Orders, BookView::Funds]);
        c.journal.push(entry);
        self.working.insert(order_id.clone(), row);
        self.publish(c);
        Ok(accepted(&order_id, "Paper order modified."))
    }

    /// Cancels a working order and releases its margin block.
    pub async fn cancel(&mut self, order_id: String) -> AppResult<PlaceResult> {
        let Some(cur) = self.working.get(&order_id).cloned() else {
            return self.not_working(&order_id).await;
        };
        let now = self.now();
        let mut row = cur;
        row.status = "CANCELLED".into();
        row.status_message = Some("Cancelled by you.".into());
        let released = row.margin_blocked_paise;
        row.margin_blocked_paise = 0;
        row.updated_at_ms = now;
        let (row, entry) = self
            .d
            .db
            .write(move |tx| {
                store::update_working_order(tx, &row)?;
                if released > 0 {
                    store::ledger(tx, row.account_epoch, now, "marginReleased", -released, Some(&row.order_id), None)?;
                }
                store::refresh_used_margin(tx, row.account_epoch, now)?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperOrderCancelled",
                    Severity::Info,
                    "paper",
                    format!("Paper order {} for {} cancelled.", row.order_id, row.symbol),
                )
                .with_payload(serde_json::json!({ "orderId": row.order_id, "releasedPaise": released }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((row, entry))
            })
            .await?;
        self.working.remove(&order_id);
        self.unwatch(&order_id);
        let mut c = Committed::default();
        c.updates.push(order_update(&row));
        c.views.extend([BookView::Orders, BookView::Funds]);
        c.journal.push(entry);
        self.publish(c);
        Ok(accepted(&order_id, "Paper order cancelled."))
    }

    /// Resets the account: cancels working orders, increments the epoch,
    /// stores the new capital (also as the default for later resets).
    pub async fn reset(&mut self, capital_paise: Paise) -> AppResult<PaperAccountView> {
        if capital_paise <= 0 {
            return Err(AppError::validation("Paper capital must be more than zero."));
        }
        let now = self.now();
        let today = self.d.clock.today_ist();
        let old_epoch = self.epoch;
        let (acc, entry, cancelled) = self
            .d
            .db
            .write(move |tx| {
                let mut cancelled = Vec::new();
                for mut o in store::load_working_orders(tx, old_epoch)? {
                    o.status = "CANCELLED".into();
                    o.status_message = Some("Cancelled by a paper account reset.".into());
                    o.margin_blocked_paise = 0;
                    o.updated_at_ms = now;
                    store::update_order(tx, &o)?;
                    cancelled.push(o);
                }
                tx.execute(
                    "UPDATE paper_account SET capital_paise = ?1, used_margin_paise = 0, realised_total_paise = 0,
                       current_trading_day = ?2, account_epoch = account_epoch + 1, updated_at_ms = ?3 WHERE id = 1",
                    rusqlite::params![capital_paise, format_date(today), now],
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO paper_config (key, value) VALUES ('capital_paise', ?1)",
                    [capital_paise.to_string()],
                )?;
                let acc = store::load_account(tx)?;
                store::ledger(tx, acc.account_epoch, now, "reset", capital_paise, None, Some("Paper account reset"))?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperAccountReset",
                    Severity::Warning,
                    "paper",
                    format!("Paper account reset with capital {}.", rupees(capital_paise)),
                )
                .with_payload(serde_json::json!({ "epoch": acc.account_epoch, "capitalPaise": capital_paise }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((acc, entry, cancelled))
            })
            .await?;
        for id in self.working.keys() {
            self.unwatch(id);
        }
        self.working.clear();
        self.epoch = acc.account_epoch;
        self.day = today;
        self.config.capital_paise = capital_paise;
        let mut c = Committed::default();
        c.updates.extend(cancelled.iter().map(order_update));
        c.events.push(AppEvent::PaperAccountReset { epoch: acc.account_epoch, capital_paise });
        c.views.extend(BookView::ALL);
        c.journal.push(entry);
        self.publish(c);
        Ok(self.account_view(&acc, 0))
    }

    // -----------------------------------------------------------------------
    // Ticks and fills
    // -----------------------------------------------------------------------

    /// Evaluates working orders of the drained tokens.
    pub async fn on_ticks(&mut self, drained: Vec<Drained>) {
        if self.working.is_empty() {
            return;
        }
        if let Err(e) = self.ensure_day().await {
            tracing::warn!(error = %e, "paper rollover failed");
        }
        let now = self.now();
        let index = self.index();
        let mut by_token: HashMap<u32, Vec<String>> = HashMap::new();
        for o in self.working.values() {
            by_token.entry(o.token).or_default().push(o.order_id.clone());
        }
        for d in drained {
            let Some(ids) = by_token.get(&d.slot.token) else { continue };
            let quote = quote_from_slot(&d.slot, d.window, now);
            for id in ids {
                let Some(o) = self.working.get(id) else { continue };
                // No matching outside the session: ticks after the close (closing
                // price updates) never fill a resting order.
                if !is_market_open(&o.exchange, ist_from_ms(now)) {
                    continue;
                }
                let tick = index.get(&o.exchange, &o.symbol).and_then(|r| r.tick_size_paise).unwrap_or(1);
                let wo = WorkingOrder {
                    action: o.action(),
                    price_type: o.price_type(),
                    price_paise: o.price_paise,
                    trigger_paise: o.trigger_paise,
                    triggered: o.status == "OPEN",
                    eligible_at_ms: o.eligible_at_ms,
                    tick_paise: tick,
                };
                let result = match evaluate(&wo, &quote, now, self.config.slippage_ticks) {
                    FillDecision::Wait => Ok(()),
                    FillDecision::Trigger => self.mark_triggered(id).await,
                    FillDecision::Fill { price_paise } => self.fill(id, price_paise).await,
                };
                if let Err(e) = result {
                    tracing::warn!(order = %id, error = %e, "paper order evaluation failed");
                }
            }
        }
    }

    async fn mark_triggered(&mut self, order_id: &str) -> AppResult<()> {
        let Some(mut row) = self.working.get(order_id).cloned() else { return Ok(()) };
        let now = self.now();
        row.status = "OPEN".into();
        row.updated_at_ms = now;
        let (row, entry) = self
            .d
            .db
            .write(move |tx| {
                store::update_working_order(tx, &row)?;
                let rec = JournalRecord::new(
                    Some(Mode::Paper),
                    "PaperOrderTriggered",
                    Severity::Info,
                    "paper",
                    format!("Paper stop-loss order {} for {} triggered.", row.order_id, row.symbol),
                )
                .with_payload(serde_json::json!({ "orderId": row.order_id, "triggerPaise": row.trigger_paise }));
                let entry = journal::insert(tx, now, &rec)?;
                Ok((row, entry))
            })
            .await?;
        let mut c = Committed::default();
        c.updates.push(order_update(&row));
        c.views.insert(BookView::Orders);
        c.journal.push(entry);
        self.working.insert(order_id.to_string(), row);
        self.publish(c);
        Ok(())
    }

    /// Fills a working order completely at `price` (one transaction).
    pub async fn fill(&mut self, order_id: &str, price: Paise) -> AppResult<()> {
        let Some(order) = self.working.get(order_id).cloned() else { return Ok(()) };
        let underlying = self.index().get(&order.exchange, &order.symbol).and_then(|r| r.name.clone());
        let now = self.now();
        let day = self.day;
        let res = self
            .d
            .db
            .write(move |tx| apply_fill_tx(tx, &order, price, now, underlying.as_deref(), day))
            .await?;
        self.working.remove(order_id);
        self.unwatch(order_id);
        let mut c = Committed::default();
        c.updates.push(order_update(&res.order));
        c.views.extend([BookView::Orders, BookView::Trades, BookView::Positions, BookView::Funds]);
        if res.holdings_changed {
            c.views.insert(BookView::Holdings);
        }
        c.journal.push(res.journal);
        self.publish(c);
        Ok(())
    }

    /// MIS square-off for one exchange: cancels pending MIS orders and closes
    /// open MIS positions with MARKET orders. Idempotent: positions that
    /// already have a pending square-off order get no second one.
    /// Returns `(positions closed, orders cancelled)`.
    pub async fn square_off(&mut self, exchange: &'static str) -> AppResult<(u32, u32)> {
        let now = self.now();
        let epoch = self.epoch;
        let day = self.day;
        let latency = self.config.latency_ms;
        let index = self.index();
        let (cancelled, created, entry) = self
            .d
            .db
            .write(move |tx| {
                let working = store::load_working_orders(tx, epoch)?;
                let mut cancelled = Vec::new();
                let mut pending: HashMap<String, i64> = HashMap::new();
                for mut o in working.into_iter().filter(|o| o.exchange == exchange && o.product == "MIS") {
                    if o.tag.as_deref() == Some(SQUAREOFF_TAG) {
                        let signed = if o.action == "BUY" { o.quantity } else { -o.quantity };
                        *pending.entry(o.symbol.clone()).or_default() += signed;
                        continue;
                    }
                    o.status = "CANCELLED".into();
                    o.status_message = Some("Cancelled by the paper MIS square-off.".into());
                    o.margin_blocked_paise = 0;
                    o.updated_at_ms = now;
                    store::update_order(tx, &o)?;
                    cancelled.push(o);
                }
                let mut created = Vec::new();
                for p in store::positions(tx, epoch)?.into_iter().filter(|p| p.exchange == exchange && p.product == "MIS") {
                    let remaining = p.net_qty() + pending.get(&p.symbol).copied().unwrap_or(0);
                    if remaining == 0 {
                        continue;
                    }
                    let token = index.get(&p.exchange, &p.symbol).map(|r| r.token).unwrap_or(p.token);
                    let mut o = PaperOrderRow {
                        order_id: String::new(),
                        account_epoch: epoch,
                        trading_day: format_date(day),
                        tag: Some(SQUAREOFF_TAG.into()),
                        symbol: p.symbol.clone(),
                        exchange: p.exchange.clone(),
                        token,
                        action: if remaining > 0 { "SELL".into() } else { "BUY".into() },
                        quantity: remaining.abs(),
                        filled_quantity: 0,
                        average_price_paise: None,
                        price_type: "MARKET".into(),
                        product: "MIS".into(),
                        price_paise: None,
                        trigger_paise: None,
                        status: "OPEN".into(),
                        status_message: Some("Placed by the paper MIS square-off.".into()),
                        margin_blocked_paise: 0,
                        eligible_at_ms: now + latency,
                        modify_count: 0,
                        created_at_ms: now,
                        updated_at_ms: now,
                    };
                    o.order_id = store::next_order_id(tx, &format_date_compact(day))?;
                    store::insert_order(tx, &o)?;
                    created.push(o);
                }
                store::refresh_used_margin(tx, epoch, now)?;
                let entry = if cancelled.is_empty() && created.is_empty() {
                    None
                } else {
                    let rec = JournalRecord::new(
                        Some(Mode::Paper),
                        "PaperSquareOff",
                        Severity::Warning,
                        "paper",
                        format!(
                            "Paper MIS square-off on {exchange}: {} positions closed with MARKET orders, {} pending orders cancelled.",
                            created.len(),
                            cancelled.len()
                        ),
                    )
                    .with_payload(serde_json::json!({
                        "exchange": exchange,
                        "created": created.iter().map(|o| o.order_id.clone()).collect::<Vec<_>>(),
                        "cancelled": cancelled.iter().map(|o| o.order_id.clone()).collect::<Vec<_>>(),
                    }));
                    Some(journal::insert(tx, now, &rec)?)
                };
                Ok((cancelled, created, entry))
            })
            .await?;
        let counts = (created.len() as u32, cancelled.len() as u32);
        if counts == (0, 0) {
            return Ok(counts);
        }
        let mut c = Committed::default();
        for o in &cancelled {
            self.working.remove(&o.order_id);
            self.unwatch(&o.order_id);
            c.updates.push(order_update(o));
        }
        for o in created {
            self.watch(&o);
            c.updates.push(order_update(&o));
            self.working.insert(o.order_id.clone(), o);
        }
        c.events.push(AppEvent::PaperSquareOff { exchange: exchange.to_string(), closed: counts.0, cancelled: counts.1 });
        c.views.extend([BookView::Orders, BookView::Funds]);
        c.journal.extend(entry);
        self.publish(c);
        Ok(counts)
    }

    /// After a new master contract: refresh the tokens of working orders and
    /// make sure each one is subscribed.
    pub async fn on_instruments_loaded(&mut self) {
        let index = self.index();
        let mut changed = Vec::new();
        for o in self.working.values_mut() {
            if let Some(r) = index.get(&o.exchange, &o.symbol) {
                if r.token != o.token {
                    o.token = r.token;
                    changed.push(o.clone());
                }
            }
        }
        if !changed.is_empty() {
            let rows = changed.clone();
            if let Err(e) = self
                .d
                .db
                .write(move |tx| {
                    for o in &rows {
                        store::update_order(tx, o)?;
                    }
                    Ok(())
                })
                .await
            {
                tracing::warn!(error = %e, "paper order tokens could not be updated");
            }
        }
        for o in self.working.values() {
            self.watch(o);
        }
    }

    // -----------------------------------------------------------------------
    // Views
    // -----------------------------------------------------------------------

    fn unrealised(&self, positions: &[PositionDbRow]) -> Paise {
        positions
            .iter()
            .filter(|p| p.net_qty() != 0)
            .filter_map(|p| {
                let ltp = self.ltp_or(p.token, p.last_price_paise)?;
                p.state().unrealised(ltp)
            })
            .sum()
    }

    fn account_view(&self, acc: &AccountRow, unrealised: Paise) -> PaperAccountView {
        PaperAccountView {
            capital_paise: acc.capital_paise,
            used_margin_paise: acc.used_margin_paise,
            realised_total_paise: acc.realised_total_paise,
            unrealised_paise: unrealised,
            available_paise: funds::available(acc.capital_paise, acc.realised_total_paise, acc.used_margin_paise, unrealised),
            account_epoch: acc.account_epoch,
            current_trading_day: acc.current_trading_day.clone(),
            charges_note: CHARGES_NOTE.into(),
            slippage_ticks: self.config.slippage_ticks,
            latency_ms: self.config.latency_ms,
            updated_at_ms: acc.updated_at_ms,
        }
    }

    async fn account_parts(&self) -> AppResult<(AccountRow, Vec<PositionDbRow>)> {
        self.d
            .db
            .read(|c| {
                let acc = store::load_account(c)?;
                let pos = store::positions(c, acc.account_epoch)?;
                Ok((acc, pos))
            })
            .await
    }

    async fn available_now(&self) -> AppResult<Paise> {
        let (acc, pos) = self.account_parts().await?;
        Ok(self.account_view(&acc, self.unrealised(&pos)).available_paise)
    }

    /// Paper account with the funds identity applied.
    pub async fn account(&mut self) -> AppResult<PaperAccountView> {
        self.ensure_day().await?;
        let (acc, pos) = self.account_parts().await?;
        Ok(self.account_view(&acc, self.unrealised(&pos)))
    }

    /// PAPER book data for one view.
    pub async fn book(&mut self, view: BookView) -> AppResult<BookData> {
        self.ensure_day().await?;
        let epoch = self.epoch;
        let day = format_date(self.day);
        let index = self.index();
        match view {
            BookView::Funds => Ok(BookData::Funds(self.funds_view().await?)),
            BookView::Orders => {
                let rows = self.d.db.read(move |c| store::orders_for_day(c, epoch, &day)).await?;
                Ok(BookData::Orders(rows.iter().map(|o| order_row(o, &index)).collect()))
            }
            BookView::Trades => {
                let rows = self.d.db.read(move |c| store::trades_for_day(c, epoch, &day)).await?;
                Ok(BookData::Trades(rows.iter().map(|t| trade_row(t, &index)).collect()))
            }
            BookView::Positions => {
                let idx = index.clone();
                let rows = self
                    .d
                    .db
                    .read(move |c| {
                        let mut out = Vec::new();
                        for p in store::positions(c, epoch)? {
                            let missing = if p.exchange == "MCX" {
                                let name = idx.get(&p.exchange, &p.symbol).and_then(|r| r.name.clone());
                                contract_multiplier(c, "MCX", name.as_deref())?.1
                            } else {
                                false
                            };
                            out.push((p, missing));
                        }
                        Ok(out)
                    })
                    .await?;
                Ok(BookData::Positions(
                    rows.iter()
                        .map(|(p, missing)| position_row(p, self.ltp_or(p.token, p.last_price_paise), &index, *missing))
                        .collect(),
                ))
            }
            BookView::Holdings => {
                let rows = self.d.db.read(move |c| store::holdings(c, epoch)).await?;
                Ok(BookData::Holdings(rows.iter().map(|h| self.holding_row(h, &index)).collect()))
            }
        }
    }

    async fn funds_view(&self) -> AppResult<FundsView> {
        let start = ist_date_time_ms(self.d.clock.today_ist(), NaiveTime::MIN);
        let (acc, pos, realised_today) = self
            .d
            .db
            .read(move |c| {
                let acc = store::load_account(c)?;
                let pos = store::positions(c, acc.account_epoch)?;
                let today = store::ledger_sum_since(c, acc.account_epoch, "realised", start)?;
                Ok((acc, pos, today))
            })
            .await?;
        let unrealised = self.unrealised(&pos);
        let view = self.account_view(&acc, unrealised);
        let seg = FundsSegmentView {
            available_margin_paise: Some(view.available_paise),
            available_cash_paise: Some(view.available_paise),
            opening_balance_paise: Some(acc.capital_paise + acc.realised_total_paise - realised_today),
            collateral_paise: None,
            debits_paise: Some(acc.used_margin_paise + (-unrealised).max(0)),
            span_paise: Some(acc.used_margin_paise),
            exposure_paise: None,
            option_premium_paise: None,
            m2m_realised_paise: Some(realised_today),
            m2m_unrealised_paise: Some(unrealised),
        };
        Ok(FundsView { equity: Some(seg), commodity: None, paper: Some(view) })
    }

    fn holding_row(&self, h: &HoldingDbRow, index: &InstrumentIndex) -> HoldingRow {
        let rec = index.get(&h.exchange, &h.symbol);
        let token = rec.map(|r| r.token);
        let slot = token.and_then(|t| self.slot(t));
        let ltp = slot.as_ref().map(|s| s.ltp_paise).filter(|p| *p > 0).or(h.last_price_paise);
        let close = slot.as_ref().and_then(|s| s.close_paise).filter(|c| *c > 0);
        let day_change = match (ltp, close) {
            (Some(l), Some(c)) => Some(l - c),
            _ => None,
        };
        HoldingRow {
            symbol: h.symbol.clone(),
            exchange: h.exchange.clone(),
            brsymbol: rec.map(|r| r.brsymbol.clone()).unwrap_or_else(|| h.symbol.clone()),
            brexchange: rec.map(|r| r.brexchange.clone()).unwrap_or_else(|| h.exchange.clone()),
            symbol_mapped: true,
            token,
            isin: None,
            quantity: h.quantity,
            t1_quantity: 0,
            average_price_paise: money::mul_div_round(h.cost_paise, 1, h.quantity.max(1)).unwrap_or(0),
            ltp_paise: ltp,
            close_paise: close,
            pnl_paise: ltp.map(|l| l * h.quantity - h.cost_paise),
            day_change_paise: day_change,
            day_change_pct: match (day_change, close) {
                (Some(ch), Some(c)) => Some(((ch as f64) * 10_000.0 / (c as f64)).round() / 100.0),
                _ => None,
            },
        }
    }
}

fn mapped_names(index: &InstrumentIndex, exchange: &str, symbol: &str) -> (String, String) {
    match index.get(exchange, symbol) {
        Some(r) => (r.brsymbol.clone(), r.brexchange.clone()),
        None => (symbol.to_string(), exchange.to_string()),
    }
}

/// Orderbook row for a paper order.
pub fn order_row(o: &PaperOrderRow, index: &InstrumentIndex) -> OrderRow {
    let (brsymbol, brexchange) = mapped_names(index, &o.exchange, &o.symbol);
    let working = o.is_working();
    OrderRow {
        order_id: o.order_id.clone(),
        exchange_order_id: None,
        tag: o.tag.clone(),
        app_order: true,
        symbol: o.symbol.clone(),
        exchange: o.exchange.clone(),
        brsymbol,
        brexchange,
        symbol_mapped: true,
        token: (o.token > 0).then_some(o.token),
        action: o.action(),
        quantity: o.quantity,
        filled_quantity: o.filled_quantity,
        pending_quantity: if working { o.quantity - o.filled_quantity } else { 0 },
        cancelled_quantity: if o.status == "CANCELLED" { o.quantity - o.filled_quantity } else { 0 },
        price_type: o.price_type.clone(),
        product: o.product.clone(),
        validity: Some("DAY".into()),
        variety: Some("regular".into()),
        price_paise: o.price_paise,
        trigger_price_paise: o.trigger_paise,
        average_price_paise: o.average_price_paise,
        status: o.status.clone(),
        status_message: o.status_message.clone(),
        order_time_ms: Some(o.created_at_ms),
        exchange_time_ms: None,
        modify_count: Some(o.modify_count),
        working,
    }
}

/// Tradebook row for a paper trade.
pub fn trade_row(t: &TradeDbRow, index: &InstrumentIndex) -> TradeRow {
    let (brsymbol, brexchange) = mapped_names(index, &t.exchange, &t.symbol);
    TradeRow {
        trade_id: t.trade_id.clone(),
        order_id: t.order_id.clone(),
        exchange_order_id: None,
        symbol: t.symbol.clone(),
        exchange: t.exchange.clone(),
        brsymbol,
        brexchange,
        symbol_mapped: true,
        action: Action::parse(&t.action).unwrap_or(Action::Buy),
        quantity: t.quantity,
        price_paise: t.price_paise,
        product: t.product.clone(),
        filled_at_ms: Some(t.filled_at_ms),
    }
}

/// Positions row for a paper position (same P&L identity as `books::mtm`).
pub fn position_row(p: &PositionDbRow, ltp: Option<Paise>, index: &InstrumentIndex, multiplier_missing: bool) -> PositionRow {
    let (brsymbol, brexchange) = mapped_names(index, &p.exchange, &p.symbol);
    let st = p.state();
    let m = p.multiplier.max(1);
    let avg = |value: Paise, qty: i64| -> Option<Paise> {
        (qty > 0).then(|| money::mul_div_round(value, 1, qty.saturating_mul(m))).flatten()
    };
    let net = st.net_qty();
    let pnl = if net == 0 { st.pnl(0) } else { ltp.and_then(|l| st.pnl(l)) };
    PositionRow {
        key: position_key(Mode::Paper, &p.exchange, &p.symbol, &p.product),
        symbol: p.symbol.clone(),
        exchange: p.exchange.clone(),
        brsymbol,
        brexchange,
        symbol_mapped: true,
        token: Some(p.token),
        product: p.product.clone(),
        net_qty: net,
        overnight_qty: p.overnight_qty,
        multiplier: m,
        buy_qty: p.buy_qty,
        sell_qty: p.sell_qty,
        buy_value_paise: p.buy_value_paise,
        sell_value_paise: p.sell_value_paise,
        buy_avg_paise: avg(p.buy_value_paise, p.buy_qty),
        sell_avg_paise: avg(p.sell_value_paise, p.sell_qty),
        avg_price_paise: st.average_open_price(),
        ltp_paise: ltp,
        pnl_paise: pnl,
        realised_paise: Some(p.realised_paise),
        unrealised_paise: pnl.map(|x| x - p.realised_paise),
        multiplier_missing,
    }
}
