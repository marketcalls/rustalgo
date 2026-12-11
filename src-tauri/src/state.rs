//! Application state managed by Tauri (`State<'_, AppState>` in commands).
//!
//! Holds cloneable handles only; every actor owns its own state. Also holds the
//! in-memory trading mode (`ModeHandle`), which starts as LIVE on every launch.

use std::sync::Arc;

use parking_lot::Mutex;

use crate::books::BooksHandle;
use crate::chart_windows::ChartWindows;
use crate::clock::SharedClock;
use crate::db::journal::Journal;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventBus};
use crate::kite::instruments::InstrumentService;
use crate::kite::session::SessionHandle;
use crate::kite::KiteClient;
use crate::market::MarketDataHandle;
use crate::orders::OrderRouter;
use crate::paper::PaperHandle;
use crate::secrets::Secrets;
use crate::types::Mode;

/// Every handle the commands need.
#[derive(Clone)]
pub struct AppState {
    pub clock: SharedClock,
    pub bus: EventBus,
    pub db: Db,
    pub journal: Journal,
    pub secrets: Secrets,
    pub kite: KiteClient,
    pub mode: ModeHandle,
    pub session: SessionHandle,
    pub instruments: InstrumentService,
    pub market: MarketDataHandle,
    pub books: BooksHandle,
    pub orders: OrderRouter,
    pub paper: PaperHandle,
    /// Registry of the open pop-out chart windows (charts spec 4.5).
    pub chart_windows: ChartWindows,
}

/// The current trading mode. In memory only; LIVE on every launch; journaled
/// on change through `ModeChanged` (spec section 10).
#[derive(Clone)]
pub struct ModeHandle {
    current: Arc<Mutex<Mode>>,
    bus: EventBus,
}

impl ModeHandle {
    pub fn new(bus: EventBus) -> Self {
        Self { current: Arc::new(Mutex::new(Mode::Live)), bus }
    }

    pub fn get(&self) -> Mode {
        *self.current.lock()
    }

    /// `set_mode { target, expectedCurrent }`: the same target is a no-op; a
    /// mismatching `expected_current` returns `staleExpectation` with the actual
    /// mode in `detail`. On change publishes `ModeChanged { from, to }` (UI
    /// `mode:changed`, window title, journal, books refresh). The LIVE
    /// confirmation is the UI's job.
    pub fn set(&self, target: Mode, expected_current: Mode) -> AppResult<Mode> {
        let from = {
            let mut cur = self.current.lock();
            if *cur == target {
                return Ok(target);
            }
            if *cur != expected_current {
                return Err(AppError::stale_expectation(cur.as_str()));
            }
            let from = *cur;
            *cur = target;
            from
        };
        self.bus.publish(Some(target), AppEvent::ModeChanged { from, to: target });
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::error::ErrorKind;

    #[tokio::test]
    async fn mode_rules() {
        let bus = EventBus::new(Arc::new(FixedClock::new(0)));
        let mut rx = bus.subscribe();
        let m = ModeHandle::new(bus.clone());
        assert_eq!(m.get(), Mode::Live);
        // Same target: no-op, no event.
        assert_eq!(m.set(Mode::Live, Mode::Paper).unwrap(), Mode::Live);
        // Stale expectation.
        let e = m.set(Mode::Paper, Mode::Paper).unwrap_err();
        assert_eq!(e.kind, ErrorKind::StaleExpectation);
        assert_eq!(e.detail.as_deref(), Some("live"));
        // Real change.
        assert_eq!(m.set(Mode::Paper, Mode::Live).unwrap(), Mode::Paper);
        let env = rx.recv().await.unwrap();
        assert_eq!(env.kind(), "ModeChanged");
        assert_eq!(env.mode, Some(Mode::Paper));
        assert_eq!(bus.last_seq(), 1);
    }
}
