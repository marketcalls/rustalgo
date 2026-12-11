//! Chart history chunking (charts spec section 4.2). Pure functions plus one
//! sequential driver, used by `MarketDataHandle::chart_bars`.
//!
//! Kite accepts a limited span of days per historical request. A chart range
//! is split into consecutive chunks (oldest first), fetched one after another
//! under the existing 3 per second history limiter, then merged by candle time.
//! A range that needs more than [`MAX_HISTORY_CHUNKS`] requests is refused
//! before any request is made.

use std::future::Future;

use crate::error::{AppError, AppResult, ErrorKind};
use crate::kite::KiteError;
use crate::types::{Candle, ChartBars, HistoryInterval};

/// Most Kite requests one `get_chart_bars` call may make.
pub const MAX_HISTORY_CHUNKS: usize = 10;

/// One day in milliseconds.
const DAY_MS: i64 = 86_400_000;

/// Kite's `from` and `to` are inclusive at second resolution: a chunk ends one
/// second before the next one starts.
const STEP_MS: i64 = 1_000;

/// Message of the permission error (no historical data add-on).
pub const PERMISSION_MESSAGE: &str = "Historical data is not enabled for this Kite Connect app.";

/// Message when a range would need too many requests.
pub const TOO_MANY_CHUNKS_MESSAGE: &str =
    "This history range needs more than 10 requests to Kite. Ask for a shorter range.";

/// Kite's per-request span in days (charts spec section 3.4 table). Kite's
/// docs do not state these; `day` follows `zerodha docs/sandbox.md`.
pub fn max_days_per_request(interval: HistoryInterval) -> i64 {
    match interval {
        HistoryInterval::Minute => 60,
        HistoryInterval::Minute3 | HistoryInterval::Minute5 | HistoryInterval::Minute10 => 100,
        HistoryInterval::Minute15 | HistoryInterval::Minute30 => 200,
        HistoryInterval::Minute60 => 400,
        HistoryInterval::Day => 1900,
    }
}

/// Splits `[from_ms, to_ms]` into consecutive non-overlapping chunks, oldest
/// first. Each chunk spans at most `max_days * 86_400_000 - 1_000` ms; the next
/// chunk starts 1_000 ms after the previous end. Errors (validation) when
/// `from_ms > to_ms` or when more than [`MAX_HISTORY_CHUNKS`] chunks would be needed.
pub fn plan_chunks(interval: HistoryInterval, from_ms: i64, to_ms: i64) -> AppResult<Vec<(i64, i64)>> {
    if from_ms > to_ms {
        return Err(AppError::validation("The start of the history range is after its end."));
    }
    let span = max_days_per_request(interval) * DAY_MS - STEP_MS;
    let mut chunks = Vec::new();
    let mut start = from_ms;
    loop {
        if chunks.len() == MAX_HISTORY_CHUNKS {
            return Err(AppError::validation(TOO_MANY_CHUNKS_MESSAGE));
        }
        let end = start.saturating_add(span).min(to_ms);
        chunks.push((start, end));
        if end >= to_ms {
            return Ok(chunks);
        }
        start = end + STEP_MS;
    }
}

/// Step 1 of `chart_bars`: clamps `to_ms` to now. When nothing of the range
/// is left (it lies in the future) returns the empty reply, made without any
/// Kite call; otherwise the clamped end.
pub fn clamp_range(from_ms: i64, to_ms: i64, now_ms: i64) -> Result<i64, ChartBars> {
    let to = to_ms.min(now_ms);
    if from_ms > to {
        return Err(ChartBars { candles: Vec::new(), from_ms, to_ms: to, requests: 0 });
    }
    Ok(to)
}

/// Merges chunk results: sorted by `t`, one candle per `t` (a later part wins).
pub fn merge_candles(parts: Vec<Vec<Candle>>) -> Vec<Candle> {
    let mut by_t = std::collections::BTreeMap::new();
    for part in parts {
        for c in part {
            by_t.insert(c.t, c);
        }
    }
    by_t.into_values().collect()
}

/// Fetches every chunk in order, one at a time, stopping at the first error
/// (no partial result). Returns the merged candles and the number of requests made.
pub async fn fetch_chunks<F, Fut>(chunks: &[(i64, i64)], mut fetch: F) -> Result<(Vec<Candle>, u32), KiteError>
where
    F: FnMut(i64, i64) -> Fut,
    Fut: Future<Output = Result<Vec<Candle>, KiteError>>,
{
    let mut parts = Vec::with_capacity(chunks.len());
    let mut requests = 0u32;
    for &(from, to) in chunks {
        requests += 1;
        parts.push(fetch(from, to).await?);
    }
    Ok((merge_candles(parts), requests))
}

/// Maps a history failure. A `PermissionException` (no historical data
/// add-on) becomes a `kite` error with a fixed sentence; everything else keeps
/// the usual mapping.
pub fn map_history_error(e: KiteError) -> AppError {
    match e {
        KiteError::Rejected { ref error_type, ref message } if error_type == "PermissionException" => {
            AppError::new(ErrorKind::Kite, PERMISSION_MESSAGE).with_detail(format!("PermissionException: {message}"))
        }
        other => AppError::from(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kite::client::classify_response;

    const ALL: [HistoryInterval; 8] = [
        HistoryInterval::Minute,
        HistoryInterval::Minute3,
        HistoryInterval::Minute5,
        HistoryInterval::Minute10,
        HistoryInterval::Minute15,
        HistoryInterval::Minute30,
        HistoryInterval::Minute60,
        HistoryInterval::Day,
    ];

    fn span(i: HistoryInterval) -> i64 {
        max_days_per_request(i) * DAY_MS - STEP_MS
    }

    #[test]
    fn days_per_request_table() {
        let days: Vec<i64> = ALL.iter().map(|i| max_days_per_request(*i)).collect();
        assert_eq!(days, vec![60, 100, 100, 100, 200, 200, 400, 1900]);
    }

    #[test]
    fn plan_inside_one_chunk_and_exactly_one_span() {
        let i = HistoryInterval::Minute;
        assert_eq!(plan_chunks(i, 1_000, 5_000).unwrap(), vec![(1_000, 5_000)]);
        assert_eq!(plan_chunks(i, 7_000, 7_000).unwrap(), vec![(7_000, 7_000)]);
        let s = span(i);
        assert_eq!(plan_chunks(i, 0, s).unwrap(), vec![(0, s)]);
        // One second over a span needs a second chunk.
        assert_eq!(plan_chunks(i, 0, s + 1_000).unwrap(), vec![(0, s), (s + 1_000, s + 1_000)]);
    }

    #[test]
    fn plan_limit_is_ten_chunks() {
        for i in ALL {
            let s = span(i);
            // Ten chunks end at 10 spans plus the 9 one-second gaps.
            let ten = 10 * s + 9 * STEP_MS;
            assert_eq!(plan_chunks(i, 0, ten).unwrap().len(), 10);
            let e = plan_chunks(i, 0, ten + 1_000).unwrap_err();
            assert_eq!(e.kind, ErrorKind::Validation);
            assert_eq!(e.message, TOO_MANY_CHUNKS_MESSAGE);
        }
    }

    #[test]
    fn plan_refuses_reversed_ranges() {
        let e = plan_chunks(HistoryInterval::Day, 2_000, 1_000).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Validation);
    }

    #[test]
    fn chunks_are_contiguous_and_cover_the_range() {
        for i in ALL {
            let from = 1_765_000_000_123;
            let to = from + 7 * span(i) + 123_456;
            let chunks = plan_chunks(i, from, to).unwrap();
            assert_eq!(chunks.first().unwrap().0, from);
            assert_eq!(chunks.last().unwrap().1, to);
            for (a, b) in chunks.iter() {
                assert!(a <= b);
                assert!(b - a <= span(i));
            }
            for w in chunks.windows(2) {
                // Oldest first, non-overlapping, one second apart.
                assert_eq!(w[1].0, w[0].1 + STEP_MS);
            }
        }
    }

    fn c(t: i64, close: i64) -> Candle {
        Candle { t, o_paise: close, h_paise: close, l_paise: close, c_paise: close, v: 1, oi: None }
    }

    #[test]
    fn merge_sorts_and_later_part_wins() {
        let merged = merge_candles(vec![vec![c(3, 30), c(1, 10)], vec![c(2, 20), c(3, 31)], vec![]]);
        assert_eq!(merged, vec![c(1, 10), c(2, 20), c(3, 31)]);
        assert!(merge_candles(vec![]).is_empty());
    }

    #[tokio::test]
    async fn fetch_runs_in_order_and_stops_at_the_first_error() {
        let chunks = vec![(0, 9), (10, 19), (20, 29)];
        let mut seen = Vec::new();
        let (candles, requests) = fetch_chunks(&chunks, |f, t| {
            seen.push((f, t));
            async move { Ok(vec![c(f, 1), c(t, 2)]) }
        })
        .await
        .unwrap();
        assert_eq!(seen, chunks);
        assert_eq!(requests, 3);
        assert_eq!(candles.len(), 6);
        assert!(candles.windows(2).all(|w| w[0].t < w[1].t));

        let mut calls = 0;
        let e = fetch_chunks(&chunks, |f, _| {
            calls += 1;
            async move {
                if f == 10 {
                    Err(KiteError::Transient { message: "HTTP 502".into() })
                } else {
                    Ok(vec![c(f, 1)])
                }
            }
        })
        .await
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(matches!(e, KiteError::Transient { .. }));
    }

    #[test]
    fn future_ranges_make_no_request() {
        use crate::clock::{Clock, FixedClock};
        let clock = FixedClock::at_ist(2026, 12, 11, 10, 0, 0);
        let now = clock.now_utc_ms();
        // Entirely in the future: empty reply, no request, `to` clamped to now.
        let empty = clamp_range(now + 60_000, now + 120_000, now).unwrap_err();
        assert_eq!(empty, ChartBars { candles: vec![], from_ms: now + 60_000, to_ms: now, requests: 0 });
        // A range reaching into the future is clamped to now.
        assert_eq!(clamp_range(now - 60_000, now + 120_000, now), Ok(now));
        assert_eq!(clamp_range(now - 60_000, now - 1_000, now), Ok(now - 1_000));
    }

    #[test]
    fn permission_exception_maps_to_the_fixed_sentence() {
        let body = br#"{"status":"error","message":"Insufficient permission for that call.","error_type":"PermissionException"}"#;
        let e = classify_response(403, body).unwrap_err();
        let app = map_history_error(e);
        assert_eq!(app.kind, ErrorKind::Kite);
        assert_eq!(app.message, PERMISSION_MESSAGE);
        assert!(app.detail.as_deref().unwrap().starts_with("PermissionException"));
        // Other errors keep the usual mapping.
        let dead = map_history_error(classify_response(403, b"{}").unwrap_err());
        assert_eq!(dead.kind, ErrorKind::SessionDead);
        let other = map_history_error(KiteError::Rejected { error_type: "InputException".into(), message: "x".into() });
        assert_eq!(other.kind, ErrorKind::Kite);
        assert_eq!(other.message, "Kite rejected the request.");
    }
}
