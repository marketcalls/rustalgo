//! Realtime market data (owner: AGENT STREAM). Spec section 6.
//!
//! `MarketDataHandle` is the facade used by commands and other modules:
//! - subscriptions with owners (`SubscriptionBook`), forwarded to the WebSocket
//!   supervisor (`kite::ticker`);
//! - the conflated `LatestStore` and its consumers (UI ticks, paper fills,
//!   positions MTM);
//! - feed status (`MdStatus`, published as `md:status`);
//! - one-shot REST reads on demand: quotes, LTP, history.
//!
//! The supervisor connects on `SessionActivated`, disconnects on
//! `SessionEnded`, and re-resolves tokens on `InstrumentsLoaded` (lossless
//! inbox with `events::filters::market`).

pub mod latest;
pub mod subscriptions;
pub mod ui_ticks;

use std::sync::Arc;

use arc_swap::ArcSwap;
use parking_lot::Mutex;

use crate::clock::SharedClock;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::types::{
    Candle, HistoryInterval, InstrumentRef, LtpView, MdMode, MdStatus, QuoteView, SubscriptionOwner,
    SubscriptionView, TickView,
};

use latest::LatestStore;
use subscriptions::SubscriptionBook;

/// Everything the market data service needs.
#[derive(Clone)]
pub struct MarketDeps {
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
}

struct Inner {
    deps: MarketDeps,
    latest: Arc<LatestStore>,
    status: ArcSwap<MdStatus>,
    subs: Mutex<SubscriptionBook>,
}

/// Cloneable facade over the feed.
#[derive(Clone)]
pub struct MarketDataHandle {
    inner: Arc<Inner>,
}

impl MarketDataHandle {
    /// Creates the facade and starts the supervisor, the event listener and the
    /// UI tick emitter.
    pub fn spawn(deps: MarketDeps) -> MarketDataHandle {
        let handle = MarketDataHandle {
            inner: Arc::new(Inner {
                deps,
                latest: LatestStore::new(),
                status: ArcSwap::from_pointee(MdStatus::default()),
                subs: Mutex::new(SubscriptionBook::new()),
            }),
        };
        let d = &handle.inner.deps;
        ui_ticks::spawn(handle.inner.latest.clone(), d.bus.clone(), d.instruments.index_handle(), d.clock.clone());
        handle
    }

    /// The conflated store (consumers call `register`).
    pub fn latest(&self) -> Arc<LatestStore> {
        self.inner.latest.clone()
    }

    /// Current feed status.
    pub fn status(&self) -> MdStatus {
        let mut s = self.inner.status.load().as_ref().clone();
        s.subscription_count = self.inner.subs.lock().len() as u32;
        s
    }

    /// Adds `owner` for each instrument at `mode`. The UI may not pass a
    /// `paperOrder` owner. Errors when the set would exceed 3000 tokens.
    pub async fn subscribe(
        &self,
        items: Vec<InstrumentRef>,
        mode: MdMode,
        owner: SubscriptionOwner,
    ) -> AppResult<Vec<SubscriptionView>> {
        let _ = (items, mode, owner);
        Err(AppError::not_implemented("market data subscribe"))
    }

    /// Removes `owner` from each instrument; tokens without owners are unsubscribed.
    pub async fn unsubscribe(&self, items: Vec<InstrumentRef>, owner: SubscriptionOwner) -> AppResult<Vec<SubscriptionView>> {
        let _ = (items, owner);
        Err(AppError::not_implemented("market data unsubscribe"))
    }

    /// Removes `owner` from every token (paper order closed, positions emptied).
    pub async fn release_owner(&self, owner: SubscriptionOwner) -> AppResult<()> {
        let _ = owner;
        Err(AppError::not_implemented("market data release owner"))
    }

    /// Current LatestStore values for initial render.
    pub fn latest_ticks(&self, items: &[InstrumentRef]) -> AppResult<Vec<TickView>> {
        let _ = items;
        Err(AppError::not_implemented("latest ticks"))
    }

    /// One-shot `GET /quote` (up to 500 instruments).
    pub async fn quotes(&self, items: Vec<InstrumentRef>) -> AppResult<Vec<QuoteView>> {
        let _ = items;
        Err(AppError::not_implemented("quotes"))
    }

    /// One-shot `GET /quote/ltp`.
    pub async fn ltp(&self, items: Vec<InstrumentRef>) -> AppResult<Vec<LtpView>> {
        let _ = items;
        Err(AppError::not_implemented("ltp"))
    }

    /// One-shot historical candles (`from` and `to` are IST `YYYY-MM-DD HH:MM:SS`).
    pub async fn history(
        &self,
        instrument: InstrumentRef,
        interval: HistoryInterval,
        from: String,
        to: String,
    ) -> AppResult<Vec<Candle>> {
        let _ = (instrument, interval, from, to);
        Err(AppError::not_implemented("history"))
    }

    pub fn deps(&self) -> &MarketDeps {
        &self.inner.deps
    }
}
