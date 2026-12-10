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
use crate::events::AppEvent;
use crate::symbols::{IndexHandle, InstrumentIndex};
use crate::types::TickView;

use super::latest::{Drained, LatestStore};

/// Flush delay armed by the first dirty tick.
pub const FLUSH_DELAY: Duration = Duration::from_millis(150);

/// Starts the emitter task.
pub fn spawn(
    latest: Arc<LatestStore>,
    bus: EventBus,
    index: IndexHandle,
    clock: SharedClock,
) -> tauri::async_runtime::JoinHandle<()> {
    let consumer = latest.register("ui-ticks", false);
    tauri::async_runtime::spawn(async move {
        loop {
            // Nothing runs until a tick marks something dirty.
            consumer.changed().await;
            // The first dirty tick arms one flush; ticks arriving meanwhile
            // are conflated into the same batch.
            tokio::time::sleep(FLUSH_DELAY).await;
            let batch = batch_views(&consumer.drain(), &index.load(), clock.now_utc_ms());
            if !batch.is_empty() {
                bus.publish(None, AppEvent::Ticks(batch));
            }
        }
    })
}

/// Maps drained slots to `TickView`s; tokens missing from the index are left out.
pub fn batch_views(drained: &[Drained], index: &InstrumentIndex, now_ms: i64) -> Vec<TickView> {
    drained
        .iter()
        .filter_map(|d| index.by_token(d.slot.token).map(|rec| d.slot.to_tick_view(rec, now_ms)))
        .collect()
}
