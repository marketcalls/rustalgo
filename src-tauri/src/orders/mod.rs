//! Order routing (owner: AGENT KITE). Spec section 8.
//!
//! `OrderRouter` routes by the mode carried in the command; it never reads the
//! global mode. PAPER goes to `PaperHandle`; LIVE goes to Kite through
//! `kite::rest` with an `app_orders` intent row written first (outcome.rs) and
//! a tag from tags.rs.
//!
//! Validation before sending (both modes, [`validate_order`]): instrument
//! exists and is tradable; not an index exchange; quantity is a positive
//! multiple of `lot_size`; prices are positive multiples of the tick; CNC only
//! for NSE or BSE equity; SL limit on the correct side of the trigger.

pub mod outcome;
pub mod tags;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::clock::SharedClock;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, AppOrderOutcome, EventBus, OrderOp};
use crate::kite::instruments::InstrumentService;
use crate::kite::rest::{KiteModifyParams, KiteOrder, KiteOrderParams, OrderVariety};
use crate::kite::session::SessionHandle;
use crate::kite::{KiteAuth, KiteClient, KiteError};
use crate::money::{self, Paise};
use crate::paper::PaperHandle;
use crate::symbols::InstrumentRecord;
use crate::types::{
    Action, InstrumentRef, Mode, OrderChanges, OrderRequest, PlaceOutcome, PlaceResult, PriceType, Product, Severity,
};

use outcome::{OrderVerb, UNKNOWN_FOLLOWUP_DELAY};

/// An order that passed [`validate_order`], with its instrument row copied.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedOrder {
    pub request: OrderRequest,
    pub instrument: InstrumentRecord,
}

const INDEX_EXCHANGES: [&str; 3] = ["NSE_INDEX", "BSE_INDEX", "MCX_INDEX"];

/// Sanity cap on the quantity of one order (units, or lots on MCX). Catches a
/// typo with extra zeros before it reaches Kite, and keeps paper arithmetic
/// (quantity times price times multiplier) far from `i64` overflow.
pub const MAX_ORDER_QUANTITY: i64 = 1_000_000;

fn price_text(p: Paise) -> String {
    money::paise_to_rupee_string(p)
}

/// Checks one price: positive and a multiple of the tick.
fn check_price(label: &str, price: Paise, tick: Paise) -> AppResult<()> {
    if price <= 0 {
        return Err(AppError::validation(format!("The {label} must be greater than zero.")));
    }
    if !money::is_tick_multiple(price, tick) {
        return Err(AppError::validation(format!(
            "The {label} {} is not a multiple of the tick size {}. Enter a price in steps of {}.",
            price_text(price),
            price_text(tick),
            price_text(tick)
        )));
    }
    Ok(())
}

/// Section 8 validation shared by LIVE and PAPER. On success the request is
/// normalised: the price is kept only for LIMIT and SL, the trigger only for
/// SL and SL-M, symbol and exchange are the master contract's spelling.
pub fn validate_order(req: &OrderRequest, instrument: Option<&InstrumentRecord>) -> AppResult<ValidatedOrder> {
    let exchange = req.exchange.trim();
    if INDEX_EXCHANGES.contains(&exchange) {
        return Err(AppError::validation(format!(
            "{} is an index and cannot be traded. Pick a future or option instead.",
            req.symbol.trim()
        )));
    }
    let Some(inst) = instrument else {
        return Err(AppError::not_found(format!(
            "{} on {} is not in the master contract. Search for the symbol and pick it from the list.",
            req.symbol.trim(),
            exchange
        )));
    };
    if INDEX_EXCHANGES.contains(&inst.exchange.as_str()) {
        return Err(AppError::validation(format!(
            "{} is an index and cannot be traded. Pick a future or option instead.",
            inst.symbol
        )));
    }
    if !inst.tradable {
        return Err(AppError::validation(format!(
            "{} on {} cannot be traded from this app in Phase 1.",
            inst.symbol, inst.exchange
        )));
    }
    let lot = inst.lot_size.max(1);
    if req.quantity <= 0 {
        return Err(AppError::validation("The quantity must be greater than zero."));
    }
    if req.quantity > MAX_ORDER_QUANTITY {
        return Err(AppError::validation(format!(
            "The quantity {} is larger than this app allows for one order ({MAX_ORDER_QUANTITY}). Check for extra zeros.",
            req.quantity
        )));
    }
    if req.quantity % lot != 0 {
        return Err(AppError::validation(format!(
            "The quantity {} is not a multiple of the lot size {lot} for {}. Enter {lot}, {}, and so on.",
            req.quantity,
            inst.symbol,
            lot * 2
        )));
    }
    let Some(tick) = inst.tick_size_paise.filter(|t| *t > 0) else {
        return Err(AppError::validation(format!(
            "The tick size of {} cannot be expressed in paise, so it cannot be traded here.",
            inst.symbol
        )));
    };
    let is_equity = inst.exchange == "NSE" || inst.exchange == "BSE";
    if req.product == Product::Cnc && !is_equity {
        return Err(AppError::validation(
            "CNC is for NSE or BSE equity only. Use MIS or NRML for futures and options.",
        ));
    }
    if req.product == Product::Nrml && is_equity {
        return Err(AppError::validation("NRML is for futures and options. Use CNC or MIS for equity."));
    }

    let pt = req.price_type;
    let price = if pt.needs_price() {
        let p = req.price_paise.ok_or_else(|| AppError::validation(format!("A {} order needs a price.", pt.as_str())))?;
        check_price("price", p, tick)?;
        Some(p)
    } else {
        None
    };
    let trigger = if pt.needs_trigger() {
        let t = req
            .trigger_price_paise
            .ok_or_else(|| AppError::validation(format!("A {} order needs a trigger price.", pt.as_str())))?;
        check_price("trigger price", t, tick)?;
        Some(t)
    } else {
        None
    };
    if let (PriceType::Sl, Some(p), Some(t)) = (pt, price, trigger) {
        match req.action {
            Action::Buy if p < t => {
                return Err(AppError::validation(format!(
                    "For a BUY SL order the price ({}) must be at or above the trigger ({}).",
                    price_text(p),
                    price_text(t)
                )))
            }
            Action::Sell if p > t => {
                return Err(AppError::validation(format!(
                    "For a SELL SL order the price ({}) must be at or below the trigger ({}).",
                    price_text(p),
                    price_text(t)
                )))
            }
            _ => {}
        }
    }
    let request = OrderRequest {
        symbol: inst.symbol.clone(),
        exchange: inst.exchange.clone(),
        action: req.action,
        quantity: req.quantity,
        price_type: pt,
        product: req.product,
        price_paise: price,
        trigger_price_paise: trigger,
    };
    Ok(ValidatedOrder { request, instrument: inst.clone() })
}

/// `market_protection=-1` (automatic) on MARKET and SL-M only.
pub fn market_protection_for(pt: PriceType) -> Option<i32> {
    match pt {
        PriceType::Market | PriceType::SlM => Some(-1),
        PriceType::Limit | PriceType::Sl => None,
    }
}

/// Kite form parameters of `POST /orders/regular` for a validated order.
pub fn kite_order_params(v: &ValidatedOrder, tag: &str) -> KiteOrderParams {
    let r = &v.request;
    KiteOrderParams {
        tradingsymbol: v.instrument.brsymbol.clone(),
        exchange: v.instrument.brexchange.clone(),
        transaction_type: r.action.as_str().to_string(),
        order_type: r.price_type.as_str().to_string(),
        quantity: r.quantity,
        product: r.product.as_str().to_string(),
        price: r.price_paise,
        trigger_price: r.trigger_price_paise,
        validity: "DAY".to_string(),
        tag: tag.to_string(),
        market_protection: market_protection_for(r.price_type),
    }
}

/// Merges modify changes into the current order. Returns the full new order.
pub fn merge_changes(current: &OrderRequest, changes: &OrderChanges) -> OrderRequest {
    let pt = changes.price_type.unwrap_or(current.price_type);
    OrderRequest {
        symbol: current.symbol.clone(),
        exchange: current.exchange.clone(),
        action: current.action,
        quantity: changes.quantity.unwrap_or(current.quantity),
        price_type: pt,
        product: current.product,
        price_paise: if pt.needs_price() { changes.price_paise.or(current.price_paise) } else { None },
        trigger_price_paise: if pt.needs_trigger() {
            changes.trigger_price_paise.or(current.trigger_price_paise)
        } else {
            None
        },
    }
}

/// Kite modify form for a validated merged order (the full set, so Kite never
/// keeps a stale price for a changed order type). Validity is left out, so an
/// order placed elsewhere with IOC or TTL keeps its own validity.
pub fn kite_modify_params(r: &OrderRequest) -> KiteModifyParams {
    KiteModifyParams {
        order_type: Some(r.price_type.as_str().to_string()),
        quantity: Some(r.quantity),
        price: r.price_paise,
        trigger_price: r.trigger_price_paise,
        validity: None,
        market_protection: market_protection_for(r.price_type),
    }
}

/// True for statuses that allow Modify and Cancel: OPEN, TRIGGER PENDING and
/// any status ending in PENDING.
pub fn is_working_status(status: &str) -> bool {
    status == "OPEN" || status == "TRIGGER PENDING" || status.ends_with("PENDING")
}

/// Everything the router needs.
#[derive(Clone)]
pub struct OrderDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
    pub paper: PaperHandle,
}

/// Cloneable order router.
#[derive(Clone)]
pub struct OrderRouter {
    deps: OrderDeps,
}

/// The current state of a Kite order, as needed for modify and cancel.
struct CurrentOrder {
    order: KiteOrder,
    symbol: String,
    exchange: String,
    instrument: Option<InstrumentRecord>,
}

impl OrderRouter {
    pub fn new(deps: OrderDeps) -> Self {
        Self { deps }
    }

    /// Places an order in `mode`.
    pub async fn place(&self, mode: Mode, req: OrderRequest) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.place(req).await,
            Mode::Live => self.place_live(req).await,
        }
    }

    /// Modifies a working order in `mode`.
    pub async fn modify(&self, mode: Mode, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.modify(order_id, changes).await,
            Mode::Live => self.modify_live(order_id, changes).await,
        }
    }

    /// Cancels a working order in `mode`.
    pub async fn cancel(&self, mode: Mode, order_id: String) -> AppResult<PlaceResult> {
        match mode {
            Mode::Paper => self.deps.paper.cancel(order_id).await,
            Mode::Live => self.cancel_live(order_id).await,
        }
    }

    fn now(&self) -> i64 {
        self.deps.clock.now_utc_ms()
    }

    /// Reports a dead session to the session actor.
    fn note_failure(&self, auth: &KiteAuth, e: &KiteError) {
        if e.is_session_dead() {
            self.deps.session.report_token_rejected(auth.generation);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_outcome(
        &self,
        op: OrderOp,
        tag: &str,
        order_id: Option<String>,
        symbol: &str,
        exchange: &str,
        outcome: PlaceOutcome,
        message: Option<String>,
        error_type: Option<String>,
    ) {
        self.deps.bus.publish(
            Some(Mode::Live),
            AppEvent::AppOrderOutcome(AppOrderOutcome {
                mode: Mode::Live,
                op,
                tag: tag.to_string(),
                order_id,
                symbol: symbol.to_string(),
                exchange: exchange.to_string(),
                outcome,
                message,
                error_type,
            }),
        );
    }

    /// LIVE place: validate, tag, intent row, `POST /orders/regular` (5 s, never
    /// retried), outcome row, `AppOrderOutcome` event.
    async fn place_live(&self, req: OrderRequest) -> AppResult<PlaceResult> {
        let auth = self.deps.session.auth()?;
        let r = InstrumentRef { symbol: req.symbol.trim().to_string(), exchange: req.exchange.trim().to_string() };
        if INDEX_EXCHANGES.contains(&r.exchange.as_str()) {
            validate_order(&req, None)?;
        }
        let instrument = self.deps.instruments.resolve(&r)?;
        let v = validate_order(&req, Some(&instrument))?;

        // Tag and intent row in one transaction, before any HTTP call.
        let now = self.now();
        let (vr, brs, bre) = (v.request.clone(), v.instrument.brsymbol.clone(), v.instrument.brexchange.clone());
        let tag = self
            .deps
            .db
            .write(move |tx| {
                let tag = tags::next_tag(tx)?;
                outcome::insert_intent(tx, Mode::Live, &tag, &vr, &brs, &bre, now)?;
                Ok(tag)
            })
            .await?;
        self.deps.bus.publish(
            Some(Mode::Live),
            AppEvent::AppOrderIntent { mode: Mode::Live, tag: tag.clone(), request: v.request.clone() },
        );

        let params = kite_order_params(&v, &tag);
        let result = self.deps.kite.place_order(&auth, &params).await;
        let (outcome, order_id, err) = match result {
            Ok(id) => (PlaceOutcome::Accepted, Some(id.order_id), None),
            Err(e) => {
                self.note_failure(&auth, &e);
                (outcome::classify_failure(&e), None, Some(e))
            }
        };
        let message = outcome::message_with_detail(OrderVerb::Place, outcome, err.as_ref());
        let error_type = err.as_ref().map(|e| e.error_type().to_string());
        let kite_message = err.as_ref().map(|e| e.message().to_string());

        let (t2, oid2, et2) = (tag.clone(), order_id.clone(), error_type.clone());
        let done = self.now();
        if let Err(e) = self
            .deps
            .db
            .write(move |tx| {
                outcome::record_outcome(tx, &t2, outcome, oid2.as_deref(), et2.as_deref(), kite_message.as_deref(), done)
            })
            .await
        {
            tracing::error!(error = %e, tag = %tag, "could not record the order outcome");
        }
        self.publish_outcome(
            OrderOp::Place,
            &tag,
            order_id.clone(),
            &v.request.symbol,
            &v.request.exchange,
            outcome,
            Some(message.clone()),
            error_type.clone(),
        );
        Ok(PlaceResult { outcome, order_id, tag, message: Some(message), error_type })
    }

    /// Reads the latest state of a LIVE order and maps it to OpenAlgo.
    async fn current_order(&self, auth: &KiteAuth, order_id: &str) -> AppResult<CurrentOrder> {
        let history = self.deps.kite.order_history(auth, order_id).await.map_err(|e| {
            self.note_failure(auth, &e);
            AppError::from(e)
        })?;
        let order = history
            .into_iter()
            .last()
            .ok_or_else(|| AppError::not_found(format!("Kite has no order {order_id}. Refresh the Orders page.")))?;
        let index = self.deps.instruments.index();
        let instrument = index.by_broker(&order.exchange, &order.tradingsymbol).cloned();
        let (symbol, exchange) = match &instrument {
            Some(i) => (i.symbol.clone(), i.exchange.clone()),
            None => (order.tradingsymbol.clone(), order.exchange.clone()),
        };
        Ok(CurrentOrder { order, symbol, exchange, instrument })
    }

    fn require_working(o: &KiteOrder) -> AppResult<()> {
        if is_working_status(&o.status) {
            Ok(())
        } else {
            Err(AppError::validation(format!(
                "Order {} is {} and can no longer be changed. The Orders page shows its final status.",
                o.order_id, o.status
            )))
        }
    }

    /// The variety for the modify or cancel URL. Cover orders and unknown
    /// varieties are refused with a clear reason.
    fn variety_of(o: &KiteOrder) -> AppResult<OrderVariety> {
        OrderVariety::parse(o.variety.as_deref()).ok_or_else(|| {
            AppError::validation(format!(
                "Order {} is a {} order. This app changes regular, AMO, iceberg and auction orders only; use Kite for this one.",
                o.order_id,
                o.variety.as_deref().unwrap_or("special")
            ))
        })
    }

    fn app_tag_of(o: &KiteOrder) -> String {
        o.tag.clone().filter(|t| tags::is_app_tag(t)).unwrap_or_default()
    }

    /// LIVE modify: `PUT /orders/{variety}/{order_id}` with the order's own variety.
    async fn modify_live(&self, order_id: String, changes: OrderChanges) -> AppResult<PlaceResult> {
        let auth = self.deps.session.auth()?;
        if changes.quantity.is_none()
            && changes.price_type.is_none()
            && changes.price_paise.is_none()
            && changes.trigger_price_paise.is_none()
        {
            return Err(AppError::validation("Nothing to change. Enter a new quantity, price, trigger or price type."));
        }
        let cur = self.current_order(&auth, &order_id).await?;
        Self::require_working(&cur.order)?;
        let variety = Self::variety_of(&cur.order)?;
        let current = OrderRequest {
            symbol: cur.symbol.clone(),
            exchange: cur.exchange.clone(),
            action: Action::parse(&cur.order.transaction_type).unwrap_or(Action::Buy),
            quantity: cur.order.quantity,
            price_type: PriceType::parse(&cur.order.order_type).unwrap_or(PriceType::Limit),
            product: Product::parse(&cur.order.product).unwrap_or(Product::Mis),
            price_paise: cur.order.price.filter(|p| *p > 0),
            trigger_price_paise: cur.order.trigger_price.filter(|p| *p > 0),
        };
        let merged = merge_changes(&current, &changes);
        let merged = match &cur.instrument {
            Some(inst) => validate_order(&merged, Some(inst))?.request,
            None => {
                // Unmapped instrument: basic checks only.
                if merged.quantity <= 0 {
                    return Err(AppError::validation("The quantity must be greater than zero."));
                }
                if merged.price_type.needs_price() && !merged.price_paise.is_some_and(|p| p > 0) {
                    return Err(AppError::validation("Enter a price greater than zero."));
                }
                if merged.price_type.needs_trigger() && !merged.trigger_price_paise.is_some_and(|p| p > 0) {
                    return Err(AppError::validation("Enter a trigger price greater than zero."));
                }
                merged
            }
        };
        if merged.quantity < cur.order.filled_quantity {
            return Err(AppError::validation(format!(
                "The new quantity {} is below the {} already filled.",
                merged.quantity, cur.order.filled_quantity
            )));
        }
        let params = kite_modify_params(&merged);
        let result = self.deps.kite.modify_order(&auth, variety, &order_id, &params).await;
        self.finish_change(OrderVerb::Modify, OrderOp::Modify, &auth, &cur, order_id, result)
    }

    /// LIVE cancel: `DELETE /orders/{variety}/{order_id}` with the order's own variety.
    async fn cancel_live(&self, order_id: String) -> AppResult<PlaceResult> {
        let auth = self.deps.session.auth()?;
        let cur = self.current_order(&auth, &order_id).await?;
        Self::require_working(&cur.order)?;
        let variety = Self::variety_of(&cur.order)?;
        let result = self.deps.kite.cancel_order(&auth, variety, &order_id).await;
        self.finish_change(OrderVerb::Cancel, OrderOp::Cancel, &auth, &cur, order_id, result)
    }

    fn finish_change(
        &self,
        verb: OrderVerb,
        op: OrderOp,
        auth: &KiteAuth,
        cur: &CurrentOrder,
        order_id: String,
        result: Result<crate::kite::rest::KiteOrderId, KiteError>,
    ) -> AppResult<PlaceResult> {
        let (outcome, err) = match result {
            Ok(_) => (PlaceOutcome::Accepted, None),
            Err(e) => {
                self.note_failure(auth, &e);
                (outcome::classify_failure(&e), Some(e))
            }
        };
        let message = outcome::message_with_detail(verb, outcome, err.as_ref());
        let error_type = err.as_ref().map(|e| e.error_type().to_string());
        let tag = Self::app_tag_of(&cur.order);
        self.publish_outcome(
            op,
            &tag,
            Some(order_id.clone()),
            &cur.symbol,
            &cur.exchange,
            outcome,
            Some(message.clone()),
            error_type.clone(),
        );
        Ok(PlaceResult { outcome, order_id: Some(order_id), tag, message: Some(message), error_type })
    }

    /// Starts the follow-up task: on an `unknown` outcome, one `GET /orders`
    /// 2 s later (armed by the outcome event) matched by tag; WebSocket order
    /// frames also resolve it. Never resends.
    pub fn spawn_followups(&self) -> tauri::async_runtime::JoinHandle<()> {
        let mut inbox = self.deps.bus.inbox("orders", crate::events::filters::orders);
        let router = self.clone();
        tauri::async_runtime::spawn(async move {
            let (tx, mut rx) = mpsc::unbounded_channel::<String>();
            // tag -> (symbol, exchange)
            let mut pending: HashMap<String, (String, String)> = HashMap::new();
            loop {
                tokio::select! {
                    env = inbox.recv() => {
                        let Some(env) = env else { break };
                        match &env.event {
                            AppEvent::AppOrderOutcome(o)
                                if o.mode == Mode::Live && o.op == OrderOp::Place && o.outcome == PlaceOutcome::Unknown =>
                            {
                                pending.insert(o.tag.clone(), (o.symbol.clone(), o.exchange.clone()));
                                let tx = tx.clone();
                                let tag = o.tag.clone();
                                // One-shot timer armed by this outcome event.
                                tauri::async_runtime::spawn(async move {
                                    tokio::time::sleep(UNKNOWN_FOLLOWUP_DELAY).await;
                                    let _ = tx.send(tag);
                                });
                            }
                            AppEvent::OrderFrameReceived(f) => {
                                if let Some(tag) = f.tag.as_deref() {
                                    if let Some((symbol, exchange)) = pending.remove(tag) {
                                        router.resolve_unknown(tag, &f.order_id, &symbol, &exchange, "an order update").await;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    tag = rx.recv() => {
                        let Some(tag) = tag else { continue };
                        if let Some((symbol, exchange)) = pending.remove(&tag) {
                            router.check_unknown(&tag, &symbol, &exchange).await;
                        }
                    }
                }
            }
        })
    }

    /// The one follow-up `GET /orders` for an `unknown` place.
    async fn check_unknown(&self, tag: &str, symbol: &str, exchange: &str) {
        let auth: Arc<KiteAuth> = match self.deps.session.auth() {
            Ok(a) => a,
            Err(_) => {
                self.deps.bus.alert(
                    Some(Mode::Live),
                    Severity::Warning,
                    format!("Order {tag} for {symbol} is still unconfirmed."),
                    Some("The Kite session ended before the orderbook could be checked. Log in and check the Orders page before placing it again.".into()),
                );
                return;
            }
        };
        match self.deps.kite.orders(&auth).await {
            Ok(orders) => match orders.iter().find(|o| o.tag.as_deref() == Some(tag)) {
                Some(o) => self.resolve_unknown(tag, &o.order_id, symbol, exchange, "the orderbook").await,
                None => self.deps.bus.alert(
                    Some(Mode::Live),
                    Severity::Warning,
                    format!("Kite's orderbook has no order with tag {tag} ({symbol})."),
                    Some("The order was most likely not placed. Check the Orders page before placing it again.".into()),
                ),
            },
            Err(e) => {
                self.note_failure(&auth, &e);
                self.deps.bus.alert(
                    Some(Mode::Live),
                    Severity::Warning,
                    format!("Order {tag} for {symbol} is still unconfirmed."),
                    Some(format!(
                        "The orderbook could not be read ({}). Check the Orders page before placing it again.",
                        e.message()
                    )),
                );
            }
        }
    }

    /// Records that an `unknown` place reached Kite after all.
    async fn resolve_unknown(&self, tag: &str, order_id: &str, symbol: &str, exchange: &str, source: &str) {
        let (t, oid) = (tag.to_string(), order_id.to_string());
        let now = self.now();
        if let Err(e) = self
            .deps
            .db
            .write(move |tx| outcome::record_outcome(tx, &t, PlaceOutcome::Accepted, Some(&oid), None, None, now))
            .await
        {
            tracing::warn!(error = %e, tag, "could not record the resolved order outcome");
        }
        let message = format!("Kite has order {order_id} for tag {tag}, found through {source}. It was placed once.");
        self.publish_outcome(
            OrderOp::Place,
            tag,
            Some(order_id.to_string()),
            symbol,
            exchange,
            PlaceOutcome::Accepted,
            Some(message.clone()),
            None,
        );
        self.deps.bus.alert(Some(Mode::Live), Severity::Info, format!("Order {tag} for {symbol} was placed."), Some(message));
    }

    pub fn deps(&self) -> &OrderDeps {
        &self.deps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_statuses() {
        assert!(is_working_status("OPEN"));
        assert!(is_working_status("TRIGGER PENDING"));
        assert!(is_working_status("MODIFY VALIDATION PENDING"));
        assert!(!is_working_status("COMPLETE"));
        assert!(!is_working_status("CANCELLED"));
        assert!(!is_working_status("REJECTED"));
    }

    fn crude() -> InstrumentRecord {
        InstrumentRecord {
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            brsymbol: "CRUDEOIL26DECFUT".into(),
            brexchange: "MCX".into(),
            token: 147523591,
            exchange_token: Some(576264),
            name: Some("CRUDEOIL".into()),
            expiry: chrono::NaiveDate::from_ymd_opt(2026, 12, 18),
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

    fn nifty_opt() -> InstrumentRecord {
        InstrumentRecord {
            symbol: "NIFTY15DEC2625950CE".into(),
            exchange: "NFO".into(),
            brsymbol: "NIFTY26D1525950CE".into(),
            brexchange: "NFO".into(),
            token: 1,
            exchange_token: None,
            name: Some("NIFTY".into()),
            expiry: chrono::NaiveDate::from_ymd_opt(2026, 12, 15),
            strike_paise: Some(2_595_000),
            strike_text: None,
            instrument_type: "CE".into(),
            segment: "NFO-OPT".into(),
            lot_size: 65,
            tick_size: 0.05,
            tick_size_paise: Some(5),
            tradable: true,
        }
    }

    fn req(pt: PriceType, price: Option<Paise>, trigger: Option<Paise>) -> OrderRequest {
        OrderRequest {
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            action: Action::Buy,
            quantity: 1,
            price_type: pt,
            product: Product::Nrml,
            price_paise: price,
            trigger_price_paise: trigger,
        }
    }

    fn msg(r: AppResult<ValidatedOrder>) -> String {
        r.unwrap_err().message
    }

    #[test]
    fn validation_rules() {
        let c = crude();
        assert!(validate_order(&req(PriceType::Limit, Some(500_000), None), Some(&c)).is_ok());
        // Missing instrument, index exchange, untradable.
        assert!(validate_order(&req(PriceType::Market, None, None), None).is_err());
        let mut idx = req(PriceType::Market, None, None);
        idx.exchange = "NSE_INDEX".into();
        assert!(msg(validate_order(&idx, Some(&c))).contains("index"));
        let mut un = c.clone();
        un.tradable = false;
        assert!(validate_order(&req(PriceType::Market, None, None), Some(&un)).is_err());
        // Quantity and lot size.
        let o = nifty_opt();
        let mut q = req(PriceType::Market, None, None);
        q.quantity = 0;
        assert!(validate_order(&q, Some(&o)).is_err());
        q.quantity = 64;
        assert!(msg(validate_order(&q, Some(&o))).contains("lot size 65"));
        q.quantity = 130;
        assert!(validate_order(&q, Some(&o)).is_ok());
        // Tick multiples and positive prices.
        assert!(msg(validate_order(&req(PriceType::Limit, Some(500_050), None), Some(&c))).contains("tick size"));
        assert!(validate_order(&req(PriceType::Limit, Some(0), None), Some(&c)).is_err());
        assert!(validate_order(&req(PriceType::Limit, None, None), Some(&c)).is_err());
        assert!(validate_order(&req(PriceType::SlM, None, None), Some(&c)).is_err());
        // CNC only on NSE or BSE.
        let mut cnc = req(PriceType::Market, None, None);
        cnc.product = Product::Cnc;
        assert!(msg(validate_order(&cnc, Some(&c))).contains("CNC"));
        // NRML is not for equity.
        let mut sbin = c.clone();
        sbin.exchange = "NSE".into();
        sbin.segment = "NSE".into();
        sbin.instrument_type = "EQ".into();
        let nrml_eq = req(PriceType::Limit, Some(500_000), None);
        assert!(msg(validate_order(&nrml_eq, Some(&sbin))).contains("NRML is for futures and options"));
        // A quantity with extra zeros is refused.
        let mut huge = req(PriceType::Limit, Some(500_000), None);
        huge.quantity = MAX_ORDER_QUANTITY + 1;
        assert!(msg(validate_order(&huge, Some(&c))).contains("extra zeros"));
        // SL side rule.
        assert!(validate_order(&req(PriceType::Sl, Some(500_000), Some(499_000)), Some(&c)).is_ok());
        assert!(msg(validate_order(&req(PriceType::Sl, Some(499_000), Some(500_000)), Some(&c))).contains("BUY"));
        let mut sell = req(PriceType::Sl, Some(501_000), Some(500_000));
        sell.action = Action::Sell;
        assert!(msg(validate_order(&sell, Some(&c))).contains("SELL"));
        sell.price_paise = Some(499_000);
        assert!(validate_order(&sell, Some(&c)).is_ok());
        // Irrelevant fields are dropped.
        let v = validate_order(&req(PriceType::Market, Some(500_000), Some(1)), Some(&c)).unwrap();
        assert_eq!(v.request.price_paise, None);
        assert_eq!(v.request.trigger_price_paise, None);
        let v = validate_order(&req(PriceType::SlM, Some(500_000), Some(500_100)), Some(&c)).unwrap();
        assert_eq!(v.request.price_paise, None);
        assert_eq!(v.request.trigger_price_paise, Some(500_100));
    }

    #[test]
    fn kite_mapping() {
        let c = crude();
        let v = validate_order(&req(PriceType::Limit, Some(500_000), None), Some(&c)).unwrap();
        let p = kite_order_params(&v, "RAMT00000001");
        assert_eq!(p.tradingsymbol, "CRUDEOIL26DECFUT");
        assert_eq!(p.exchange, "MCX");
        assert_eq!(p.validity, "DAY");
        assert_eq!(p.market_protection, None);
        let form = p.to_form();
        assert!(form.contains(&("price", "5000.00".to_string())) || form.contains(&("price", "5000".to_string())));
        assert!(form.contains(&("tag", "RAMT00000001".to_string())));
        assert!(!form.iter().any(|(k, _)| *k == "market_protection" || *k == "trigger_price"));

        let v = validate_order(&req(PriceType::Market, None, None), Some(&c)).unwrap();
        let p = kite_order_params(&v, "RAMT00000002");
        assert_eq!(p.market_protection, Some(-1));
        assert!(p.to_form().contains(&("market_protection", "-1".to_string())));
        assert!(!p.to_form().iter().any(|(k, _)| *k == "price"));

        let v = validate_order(&req(PriceType::SlM, None, Some(500_000)), Some(&c)).unwrap();
        assert_eq!(kite_order_params(&v, "T").market_protection, Some(-1));
        let v = validate_order(&req(PriceType::Sl, Some(500_100), Some(500_000)), Some(&c)).unwrap();
        assert_eq!(kite_order_params(&v, "T").market_protection, None);
    }

    #[test]
    fn modify_merge() {
        let cur = req(PriceType::Limit, Some(500_000), None);
        // Change to SL-M: price dropped, trigger taken from changes.
        let m = merge_changes(
            &cur,
            &OrderChanges { price_type: Some(PriceType::SlM), trigger_price_paise: Some(499_000), ..Default::default() },
        );
        assert_eq!(m.price_paise, None);
        assert_eq!(m.trigger_price_paise, Some(499_000));
        let p = kite_modify_params(&m);
        assert_eq!(p.market_protection, Some(-1));
        assert_eq!(p.order_type.as_deref(), Some("SL-M"));
        // Quantity only: price kept.
        let m = merge_changes(&cur, &OrderChanges { quantity: Some(3), ..Default::default() });
        assert_eq!(m.quantity, 3);
        assert_eq!(m.price_paise, Some(500_000));
        assert_eq!(kite_modify_params(&m).market_protection, None);
        // Validity is never forced to DAY on modify.
        assert_eq!(kite_modify_params(&m).validity, None);
    }

    #[test]
    fn modify_and_cancel_use_the_order_variety() {
        assert_eq!(OrderVariety::parse(None), Some(OrderVariety::Regular));
        assert_eq!(OrderVariety::parse(Some("amo")).map(OrderVariety::as_str), Some("amo"));
        assert_eq!(OrderVariety::parse(Some("iceberg")).map(OrderVariety::as_str), Some("iceberg"));
        assert_eq!(OrderVariety::parse(Some("auction")).map(OrderVariety::as_str), Some("auction"));
        assert_eq!(OrderVariety::parse(Some("co")), None);
    }
}
