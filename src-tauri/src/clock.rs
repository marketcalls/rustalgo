//! Injectable clock and IST calendar helpers.
//!
//! IST is always computed with chrono-tz `Asia/Kolkata`, never from the OS time
//! zone. Code that needs "now" takes an `Arc<dyn Clock>` so tests can use
//! `FixedClock`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

/// India Standard Time.
pub const IST: Tz = chrono_tz::Asia::Kolkata;

/// Source of the current time.
pub trait Clock: Send + Sync + 'static {
    /// Current UTC time in epoch milliseconds.
    fn now_utc_ms(&self) -> i64;

    /// Current time in IST.
    fn now_ist(&self) -> DateTime<Tz> {
        ist_from_ms(self.now_utc_ms())
    }

    /// Current IST calendar date.
    fn today_ist(&self) -> NaiveDate {
        self.now_ist().date_naive()
    }
}

/// Shared clock handle.
pub type SharedClock = Arc<dyn Clock>;

/// The real wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc_ms(&self) -> i64 {
        Utc::now().timestamp_millis()
    }
}

/// A settable clock for tests.
#[derive(Debug, Default)]
pub struct FixedClock {
    ms: AtomicI64,
}

impl FixedClock {
    pub fn new(ms: i64) -> Self {
        Self { ms: AtomicI64::new(ms) }
    }

    /// Clock fixed at an IST wall time.
    pub fn at_ist(y: i32, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> Self {
        Self::new(ist_ms(y, m, d, hh, mm, ss))
    }

    pub fn set(&self, ms: i64) {
        self.ms.store(ms, Ordering::SeqCst);
    }

    pub fn advance_ms(&self, delta: i64) {
        self.ms.fetch_add(delta, Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now_utc_ms(&self) -> i64 {
        self.ms.load(Ordering::SeqCst)
    }
}

/// Converts UTC epoch ms to an IST date time.
pub fn ist_from_ms(ms: i64) -> DateTime<Tz> {
    let utc = DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
    utc.with_timezone(&IST)
}

/// IST calendar date of an instant.
pub fn ist_date(ms: i64) -> NaiveDate {
    ist_from_ms(ms).date_naive()
}

/// Epoch ms of an IST wall time. IST has no DST, so the mapping is unique.
pub fn ist_ms(y: i32, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> i64 {
    let date = NaiveDate::from_ymd_opt(y, m, d).expect("valid date");
    let time = NaiveTime::from_hms_opt(hh, mm, ss).expect("valid time");
    ist_naive_to_ms(date.and_time(time))
}

/// Epoch ms of an IST date at a wall time.
pub fn ist_date_time_ms(date: NaiveDate, time: NaiveTime) -> i64 {
    ist_naive_to_ms(date.and_time(time))
}

fn ist_naive_to_ms(naive: NaiveDateTime) -> i64 {
    IST.from_local_datetime(&naive)
        .single()
        .expect("IST has no ambiguous or missing local times")
        .timestamp_millis()
}

/// `YYYY-MM-DD HH:MM:SS` in IST (journal `at_ist`, Kite historical `from` and `to`).
pub fn format_ist_datetime(ms: i64) -> String {
    ist_from_ms(ms).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// `HH:MM:SS` in IST.
pub fn format_ist_hms(ms: i64) -> String {
    ist_from_ms(ms).format("%H:%M:%S").to_string()
}

/// `YYYY-MM-DD` (ISO date) of an IST date.
pub fn format_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// `YYYYMMDD` (used in paper order and trade ids).
pub fn format_date_compact(date: NaiveDate) -> String {
    date.format("%Y%m%d").to_string()
}

/// Parses `YYYY-MM-DD HH:MM:SS` as an IST wall time (Kite timestamps are IST).
pub fn parse_ist_datetime(s: &str) -> Option<i64> {
    let naive = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S").ok()?;
    Some(ist_naive_to_ms(naive))
}

/// Parses an ISO date `YYYY-MM-DD`.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// Kite session expiry: the first 06:00 IST strictly after `instant_ms`
/// (kite user.md). Exactly 06:00:00.000 maps to 06:00 the next day.
pub fn next_6am_ist_after(instant_ms: i64) -> i64 {
    let six = NaiveTime::from_hms_opt(6, 0, 0).expect("valid time");
    let date = ist_date(instant_ms);
    let today_six = ist_date_time_ms(date, six);
    if instant_ms < today_six {
        today_six
    } else {
        ist_date_time_ms(date + Duration::days(1), six)
    }
}

pub fn is_weekend(date: NaiveDate) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// The nth (1 based) given weekday of a month.
fn nth_weekday(year: i32, month: u32, weekday: Weekday, n: u32) -> NaiveDate {
    NaiveDate::from_weekday_of_month_opt(year, month, weekday, n as u8).expect("valid nth weekday")
}

/// True when the United States is on standard time on this calendar date:
/// from the first Sunday of November until the day before the second Sunday of
/// March. Used for MCX session timing (spec section 9).
pub fn us_on_standard_time(date: NaiveDate) -> bool {
    let year = date.year();
    let dst_start = nth_weekday(year, 3, Weekday::Sun, 2);
    let dst_end = nth_weekday(year, 11, Weekday::Sun, 1);
    !(date >= dst_start && date < dst_end)
}

/// MCX market close (IST) for a date: 23:55 when the US is on standard time, else 23:30.
pub fn mcx_close_ist(date: NaiveDate) -> NaiveTime {
    if us_on_standard_time(date) {
        NaiveTime::from_hms_opt(23, 55, 0).expect("valid time")
    } else {
        NaiveTime::from_hms_opt(23, 30, 0).expect("valid time")
    }
}

/// MCX paper MIS square-off (IST): 23:45 on US standard time, else 23:20.
pub fn mcx_squareoff_ist(date: NaiveDate) -> NaiveTime {
    if us_on_standard_time(date) {
        NaiveTime::from_hms_opt(23, 45, 0).expect("valid time")
    } else {
        NaiveTime::from_hms_opt(23, 20, 0).expect("valid time")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_first_6am_ist_strictly_after() {
        // 10:15 IST on 10 Dec gives 06:00 on 11 Dec.
        let login = ist_ms(2026, 12, 10, 10, 15, 0);
        assert_eq!(next_6am_ist_after(login), ist_ms(2026, 12, 11, 6, 0, 0));
        // 00:30 IST (after midnight, before 06:00) gives 06:00 the same day.
        let late = ist_ms(2026, 12, 11, 0, 30, 0);
        assert_eq!(next_6am_ist_after(late), ist_ms(2026, 12, 11, 6, 0, 0));
        // Exactly 06:00 gives 06:00 the next day.
        let six = ist_ms(2026, 12, 11, 6, 0, 0);
        assert_eq!(next_6am_ist_after(six), ist_ms(2026, 12, 12, 6, 0, 0));
        // One millisecond before 06:00 gives the same day.
        assert_eq!(next_6am_ist_after(six - 1), six);
    }

    #[test]
    fn ist_is_utc_plus_530_regardless_of_os() {
        let ms = ist_ms(2026, 12, 10, 5, 30, 0);
        assert_eq!(ms, Utc.with_ymd_and_hms(2026, 12, 10, 0, 0, 0).unwrap().timestamp_millis());
        assert_eq!(format_ist_datetime(ms), "2026-12-10 05:30:00");
        assert_eq!(format_ist_hms(ms), "05:30:00");
        assert_eq!(parse_ist_datetime("2026-12-10 05:30:00"), Some(ms));
    }

    #[test]
    fn mcx_close_follows_us_standard_time() {
        // 2026: DST starts Sun 8 Mar, ends Sun 1 Nov.
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        assert!(us_on_standard_time(d(2026, 12, 10)));
        assert!(us_on_standard_time(d(2026, 3, 7)));
        assert!(!us_on_standard_time(d(2026, 3, 8)));
        assert!(!us_on_standard_time(d(2026, 10, 31)));
        assert!(us_on_standard_time(d(2026, 11, 1)));
        assert_eq!(mcx_close_ist(d(2026, 12, 10)), NaiveTime::from_hms_opt(23, 55, 0).unwrap());
        assert_eq!(mcx_close_ist(d(2026, 7, 1)), NaiveTime::from_hms_opt(23, 30, 0).unwrap());
        assert_eq!(mcx_squareoff_ist(d(2026, 12, 10)), NaiveTime::from_hms_opt(23, 45, 0).unwrap());
        assert_eq!(mcx_squareoff_ist(d(2026, 7, 1)), NaiveTime::from_hms_opt(23, 20, 0).unwrap());
    }

    #[test]
    fn fixed_clock_moves_only_when_told() {
        let c = FixedClock::at_ist(2026, 12, 10, 9, 0, 0);
        assert_eq!(c.today_ist(), NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
        c.advance_ms(15 * 3600 * 1000);
        assert_eq!(c.today_ist(), NaiveDate::from_ymd_opt(2026, 12, 11).unwrap());
        assert!(!is_weekend(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()));
        assert!(is_weekend(NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()));
    }
}
