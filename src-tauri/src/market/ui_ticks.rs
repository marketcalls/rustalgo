//! UI tick emitter (owner: AGENT STREAM). Spec section 6.
//!
//! Registers a `LatestStore` consumer. The first dirty tick after a flush arms
//! one 150 ms one-shot timer; when it fires, all changed slots are published as
//! one `AppEvent::Ticks` batch (UI event `md:ticks`). Nothing runs while
//! nothing changes: there is no periodic timer.

use std::sync::Arc;
use std::time::Duration;

use crate::clock::SharedClock;
use crate::events::EventBus;
use crate::symbols::IndexHandle;

use super::latest::LatestStore;

/// Flush delay armed by the first dirty tick.
pub const FLUSH_DELAY: Duration = Duration::from_millis(150);

/// Starts the emitter task.
pub fn spawn(
    latest: Arc<LatestStore>,
    bus: EventBus,
    index: IndexHandle,
    clock: SharedClock,
) -> tauri::async_runtime::JoinHandle<()> {
    let _ = (latest, bus, index, clock);
    tauri::async_runtime::spawn(async move {
        // AGENT STREAM: register a consumer, wait on `changed()`, sleep
        // FLUSH_DELAY once, drain, map to TickView, publish AppEvent::Ticks.
    })
}
