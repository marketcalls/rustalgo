//! Pop-out chart windows (charts spec section 4.5).
//!
//! A registry of the open chart windows (`chart-1` to `chart-8`) and what each
//! one shows. A new window learns its instrument through
//! `get_chart_window_init` (no query string); it reports changes through
//! `set_chart_window_instrument`, which also sets the native title. The entry
//! is removed when the window is destroyed (`lib.rs`, `on_window_event`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::error::{AppError, AppResult};
use crate::types::{is_chart_interval_code, ChartWindowView, CHART_INTERVALS, DEFAULT_CHART_INTERVAL};

/// Label prefix of the chart windows.
pub const CHART_WINDOW_PREFIX: &str = "chart-";

/// Most chart windows open at once.
pub const MAX_CHART_WINDOWS: u32 = 8;

/// Longest symbol or exchange text accepted from a chart window.
const MAX_FIELD_CHARS: usize = 64;

/// What one chart window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartWindowEntry {
    pub symbol: String,
    pub exchange: String,
    pub interval: String,
}

impl ChartWindowEntry {
    pub fn view(&self, label: &str, reused: bool) -> ChartWindowView {
        ChartWindowView {
            label: label.to_string(),
            symbol: self.symbol.clone(),
            exchange: self.exchange.clone(),
            interval: self.interval.clone(),
            reused,
        }
    }
}

/// What `open_chart_window` must do after consulting the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenPlan {
    /// A window already shows the instrument: focus it.
    Reuse(ChartWindowView),
    /// The entry is registered under this label: build the window.
    Build(String),
}

/// Lowest free `chart-<n>` with n in 1..=8 given the labels in use, or `None`.
pub fn next_free_label(in_use: &[String]) -> Option<String> {
    (1..=MAX_CHART_WINDOWS).map(|n| format!("{CHART_WINDOW_PREFIX}{n}")).find(|l| !in_use.iter().any(|u| u == l))
}

/// Native window title: `RustAlgo chart - <symbol> <exchange> <interval>`.
pub fn window_title(symbol: &str, exchange: &str, interval: &str) -> String {
    format!("{} chart - {symbol} {exchange} {interval}", crate::APP_NAME)
}

/// The interval a window opens with or reports: `None` (or blank) gives the
/// default; anything that fails [`is_chart_interval_code`] is refused.
pub fn validate_interval(interval: Option<&str>) -> AppResult<String> {
    let code = interval.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_CHART_INTERVAL);
    if is_chart_interval_code(code) {
        Ok(code.to_string())
    } else {
        Err(AppError::validation("Unknown chart interval."))
    }
}

/// Trims a symbol or exchange reported by a chart window: 1 to 64 characters,
/// no control characters.
pub fn validate_field(value: &str) -> AppResult<String> {
    let v = value.trim();
    let n = v.chars().count();
    if n == 0 || n > MAX_FIELD_CHARS || v.chars().any(char::is_control) {
        return Err(AppError::validation("Pick a symbol from the search list."));
    }
    Ok(v.to_string())
}

/// True for a `chart-<n>` label (any number).
pub fn is_chart_label(label: &str) -> bool {
    label != "main" && crate::events::is_ui_window(label)
}

#[derive(Default)]
struct Registry {
    entries: BTreeMap<String, ChartWindowEntry>,
    /// Labels registered by `plan_open` whose window is still being built.
    building: BTreeSet<String>,
}

/// Shared registry of the open chart windows, by label.
#[derive(Clone, Default)]
pub struct ChartWindows {
    inner: Arc<Mutex<Registry>>,
}

impl ChartWindows {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decides under one lock whether to focus an open window or to register
    /// a new one. `open_labels` are the chart window labels that exist now:
    /// a registry entry without a window (and not being built) is dropped as
    /// stale, and a window without an entry still blocks its label.
    pub fn plan_open(&self, entry: ChartWindowEntry, open_labels: &[String]) -> AppResult<OpenPlan> {
        let mut guard = self.inner.lock();
        let reg = &mut *guard;
        let building = &reg.building;
        reg.entries.retain(|label, _| building.contains(label) || open_labels.iter().any(|l| l == label));
        if let Some((label, e)) =
            reg.entries.iter().find(|(_, e)| e.symbol == entry.symbol && e.exchange == entry.exchange)
        {
            return Ok(OpenPlan::Reuse(e.view(label, true)));
        }
        let mut in_use: Vec<String> = reg.entries.keys().cloned().collect();
        in_use.extend(open_labels.iter().cloned());
        let Some(label) = next_free_label(&in_use) else {
            return Err(AppError::validation("At most 8 chart windows can be open. Close one first."));
        };
        reg.entries.insert(label.clone(), entry);
        reg.building.insert(label.clone());
        Ok(OpenPlan::Build(label))
    }

    /// The window of a `Build` plan exists now.
    pub fn mark_built(&self, label: &str) {
        self.inner.lock().building.remove(label);
    }

    /// The entry of a window, as a view.
    pub fn get(&self, label: &str) -> Option<ChartWindowView> {
        self.inner.lock().entries.get(label).map(|e| e.view(label, false))
    }

    /// Replaces what a registered window shows. `None` when it is not registered.
    pub fn update(&self, label: &str, entry: ChartWindowEntry) -> Option<ChartWindowView> {
        let mut reg = self.inner.lock();
        let slot = reg.entries.get_mut(label)?;
        *slot = entry;
        Some(slot.view(label, false))
    }

    /// Forgets a window (destroyed, or its build failed).
    pub fn remove(&self, label: &str) -> Option<ChartWindowEntry> {
        let mut reg = self.inner.lock();
        reg.building.remove(label);
        reg.entries.remove(label)
    }

    /// Every registered window, by label.
    pub fn list(&self) -> Vec<ChartWindowView> {
        self.inner.lock().entries.iter().map(|(l, e)| e.view(l, false)).collect()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The codes of the widget list, for tests.
pub fn interval_codes() -> &'static [&'static str] {
    &CHART_INTERVALS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn labels(ns: &[u32]) -> Vec<String> {
        ns.iter().map(|n| format!("chart-{n}")).collect()
    }

    fn entry(sym: &str) -> ChartWindowEntry {
        ChartWindowEntry { symbol: sym.into(), exchange: "NSE".into(), interval: "5m".into() }
    }

    #[test]
    fn next_free_label_takes_the_lowest_gap() {
        assert_eq!(next_free_label(&[]).as_deref(), Some("chart-1"));
        assert_eq!(next_free_label(&labels(&[1, 2, 4])).as_deref(), Some("chart-3"));
        assert_eq!(next_free_label(&labels(&[2, 3])).as_deref(), Some("chart-1"));
        assert_eq!(next_free_label(&labels(&[1, 2, 3, 4, 5, 6, 7])).as_deref(), Some("chart-8"));
        assert_eq!(next_free_label(&labels(&[1, 2, 3, 4, 5, 6, 7, 8])), None);
    }

    #[test]
    fn title_and_intervals() {
        assert_eq!(window_title("NIFTY", "NSE_INDEX", "5m"), "RustAlgo chart - NIFTY NSE_INDEX 5m");
        assert_eq!(validate_interval(None).unwrap(), "5m");
        assert_eq!(validate_interval(Some("")).unwrap(), "5m");
        for code in interval_codes() {
            assert_eq!(validate_interval(Some(code)).unwrap(), *code);
        }
        for code in ["45m", "2h", "3MO"] {
            assert_eq!(validate_interval(Some(code)).unwrap(), code);
        }
        for bad in ["30s", "100T", "0m", "1000m", "1M", "1mo", "1s", "day"] {
            let e = validate_interval(Some(bad)).unwrap_err();
            assert_eq!(e.kind, ErrorKind::Validation);
            assert_eq!(e.message, "Unknown chart interval.");
        }
        assert_eq!(validate_field("  NIFTY ").unwrap(), "NIFTY");
        assert!(validate_field("").is_err());
        assert!(validate_field("A\u{0007}").is_err());
        assert!(validate_field(&"A".repeat(65)).is_err());
        assert!(is_chart_label("chart-3") && !is_chart_label("main") && !is_chart_label("kite-login"));
    }

    #[test]
    fn registry_reuses_limits_and_drops_stale_entries() {
        let reg = ChartWindows::new();
        let OpenPlan::Build(l1) = reg.plan_open(entry("A"), &[]).unwrap() else { panic!("build") };
        assert_eq!(l1, "chart-1");
        // While chart-1 is being built its entry is not stale.
        let OpenPlan::Build(lb) = reg.plan_open(entry("X"), &[]).unwrap() else { panic!("build") };
        assert_eq!(lb, "chart-2");
        assert!(reg.remove("chart-2").is_some());
        reg.mark_built("chart-1");
        // The same instrument focuses the open window.
        let open = labels(&[1]);
        match reg.plan_open(entry("A"), &open).unwrap() {
            OpenPlan::Reuse(v) => {
                assert_eq!(v.label, "chart-1");
                assert!(v.reused);
            }
            other => panic!("{other:?}"),
        }
        // A window without an entry still blocks its label.
        let OpenPlan::Build(l2) = reg.plan_open(entry("B"), &labels(&[1, 2])).unwrap() else { panic!("build") };
        assert_eq!(l2, "chart-3");
        // An entry whose window is gone is dropped.
        let OpenPlan::Build(l3) = reg.plan_open(entry("C"), &labels(&[3])).unwrap() else { panic!("build") };
        assert_eq!(l3, "chart-1");
        assert_eq!(reg.len(), 2);
        assert!(reg.get("chart-1").is_some_and(|v| v.symbol == "C"));
        // Eight open windows: the ninth is refused.
        let all = labels(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let e = reg.plan_open(entry("Z"), &all).unwrap_err();
        assert_eq!(e.message, "At most 8 chart windows can be open. Close one first.");
        // Update and remove.
        let v = reg.update("chart-3", entry("D")).unwrap();
        assert_eq!((v.label.as_str(), v.symbol.as_str(), v.reused), ("chart-3", "D", false));
        assert!(reg.update("chart-7", entry("D")).is_none());
        assert_eq!(reg.list().len(), 2);
        assert!(reg.remove("chart-3").is_some());
        assert!(reg.get("chart-3").is_none());
    }
}
