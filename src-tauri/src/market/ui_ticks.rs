//! UI tick emitter (owner: AGENT STREAM). Spec section 6.
//!
//! Registers a `LatestStore` consumer. The first dirty tick after a flush arms
//! one 150 ms one-shot timer; when it fires, all changed slots are published as
//! one `AppEvent::Ticks` batch (UI event `md:ticks`). Nothing runs while
//! nothing changes: there is no periodic timer.
//!
//! The consumer tracks windows (charts spec 4.2): each `TickView` in a batch
//! carries the lowest and highest LTP since the previous batch
//! (`windowLowPaise`, `windowHighPaise`), so the chart's live bars keep
//! intrabar extremes that fell between two batches.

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
    let consumer = latest.register("ui-ticks", true);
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

/// Maps drained slots to `TickView`s; tokens missing from the index are left
/// out. The drained window `(min, max)` becomes `windowLowPaise` and
/// `windowHighPaise`.
pub fn batch_views(drained: &[Drained], index: &InstrumentIndex, now_ms: i64) -> Vec<TickView> {
    drained
        .iter()
        .filter_map(|d| {
            index.by_token(d.slot.token).map(|rec| {
                let mut view = d.slot.to_tick_view(rec, now_ms);
                if let Some((lo, hi)) = d.window {
                    view.window_low_paise = Some(lo);
                    view.window_high_paise = Some(hi);
                }
                view
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::latest::Slot;
    use crate::symbols::InstrumentRecord;

    fn rec(token: u32) -> InstrumentRecord {
        InstrumentRecord {
            symbol: "CRUDEOIL18DEC26FUT".into(),
            exchange: "MCX".into(),
            brsymbol: "CRUDEOIL26DECFUT".into(),
            brexchange: "MCX".into(),
            token,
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
        }
    }

    #[test]
    fn batch_views_copy_the_drained_window() {
        let index = InstrumentIndex::build(vec![rec(7)], 1);
        let slot = Slot { token: 7, ltp_paise: 512_300, ltp_at_ms: 1_000, received_at_ms: 1_000, ..Slot::default() };
        let drained = vec![
            Drained { slot: slot.clone(), window: Some((512_000, 512_600)) },
            Drained { slot: Slot { token: 99, ..slot.clone() }, window: Some((1, 2)) },
        ];
        let views = batch_views(&drained, &index, 1_500);
        // The token missing from the index is left out.
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].window_low_paise, Some(512_000));
        assert_eq!(views[0].window_high_paise, Some(512_600));
        assert_eq!(views[0].ltp_paise, 512_300);
        let json = serde_json::to_value(&views[0]).unwrap();
        assert_eq!(json["windowLowPaise"], 512_000);
        assert_eq!(json["windowHighPaise"], 512_600);
        // Without a window the fields stay absent.
        let views = batch_views(&[Drained { slot, window: None }], &index, 1_500);
        assert_eq!(views[0].window_low_paise, None);
        assert_eq!(views[0].window_high_paise, None);
    }
}
