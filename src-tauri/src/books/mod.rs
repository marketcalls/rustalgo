//! Funds and books (owner: AGENT KITE). Spec section 7.
//!
//! `BooksActor` keeps one versioned snapshot per (mode, view) and emits
//! `books:snapshot`. LIVE data comes from `KiteBooks` (`live.rs`), PAPER data
//! from the paper engine; both return identical types in paise.
//!
//! LIVE refresh triggers, all one-shot (lossless inbox with
//! `events::filters::books`): `SessionActivated`; `FeedReconnected`;
//! `OrderFrameReceived` (fold the frame into the cached orderbook at once, then
//! a 300 ms debounce and `GET /orders`; on a filled quantity increase also
//! trades, positions and funds after a 500 ms debounce); `AppOrderOutcome`;
//! `ModeChanged`; `BooksRefreshRequested`. Debounces are armed by events only.
//! PAPER: `PaperCommitted` re-reads the changed views from the paper engine.
//!
//! A failed read keeps the last good data with `status: unavailable` and its
//! age; never an empty list and never zero.

pub mod live;
pub mod mtm;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;

use crate::clock::SharedClock;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::market::MarketDataHandle;
use crate::paper::PaperHandle;
use crate::types::{BookData, BookSnapshot, BookView, FundsView, HoldingRow, Mode, OrderRow, PositionRow, Started, TradeRow};

/// Debounce for `GET /orders` after an order frame.
pub const ORDERS_DEBOUNCE: Duration = Duration::from_millis(300);
/// Debounce for trades, positions and funds after a fill.
pub const FILL_DEBOUNCE: Duration = Duration::from_millis(500);

/// A source of book data for one mode.
pub trait BooksSource: Send + Sync {
    fn funds(&self) -> impl Future<Output = AppResult<FundsView>> + Send;
    fn orders(&self) -> impl Future<Output = AppResult<Vec<OrderRow>>> + Send;
    fn trades(&self) -> impl Future<Output = AppResult<Vec<TradeRow>>> + Send;
    fn positions(&self) -> impl Future<Output = AppResult<Vec<PositionRow>>> + Send;
    fn holdings(&self) -> impl Future<Output = AppResult<Vec<HoldingRow>>> + Send;
}

/// Fetches one view from a source.
pub async fn fetch_view<S: BooksSource>(source: &S, view: BookView) -> AppResult<BookData> {
    Ok(match view {
        BookView::Funds => BookData::Funds(source.funds().await?),
        BookView::Orders => BookData::Orders(source.orders().await?),
        BookView::Trades => BookData::Trades(source.trades().await?),
        BookView::Positions => BookData::Positions(source.positions().await?),
        BookView::Holdings => BookData::Holdings(source.holdings().await?),
    })
}

/// Everything the books actor needs.
#[derive(Clone)]
pub struct BooksDeps {
    pub bus: EventBus,
    pub clock: SharedClock,
    pub kite: KiteClient,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
    pub market: MarketDataHandle,
    pub paper: PaperHandle,
}

struct Inner {
    deps: BooksDeps,
    snapshots: RwLock<HashMap<(Mode, BookView), BookSnapshot>>,
}

/// Cloneable handle to the books actor.
#[derive(Clone)]
pub struct BooksHandle {
    inner: Arc<Inner>,
}

impl BooksHandle {
    /// Creates the handle and starts the actor (event inbox) and the MTM task.
    pub fn spawn(deps: BooksDeps) -> BooksHandle {
        BooksHandle { inner: Arc::new(Inner { deps, snapshots: RwLock::new(HashMap::new()) }) }
    }

    /// Latest snapshot for (mode, view). When none exists yet, fetches once.
    pub async fn get(&self, mode: Mode, view: BookView) -> AppResult<BookSnapshot> {
        let _ = (mode, view);
        Err(AppError::not_implemented("get_book"))
    }

    /// Starts a one-shot refresh of `views` (all when `None`). Results arrive as
    /// `books:snapshot`.
    pub async fn refresh(&self, mode: Mode, views: Option<Vec<BookView>>) -> AppResult<Started> {
        let _ = (mode, views);
        Err(AppError::not_implemented("refresh_books"))
    }

    /// Cached snapshot without fetching.
    pub fn cached(&self, mode: Mode, view: BookView) -> Option<BookSnapshot> {
        self.inner.snapshots.read().get(&(mode, view)).cloned()
    }

    pub fn deps(&self) -> &BooksDeps {
        &self.inner.deps
    }
}
