//! Pop-out chart window commands (charts spec section 4.5).

use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::chart_windows::{
    is_chart_label, validate_field, validate_interval, window_title, ChartWindowEntry, OpenPlan,
};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::types::{ChartWindowView, InstrumentRef};

/// Labels of the chart windows that exist now.
fn open_chart_labels(app: &tauri::AppHandle) -> Vec<String> {
    app.webview_windows().into_keys().filter(|l| is_chart_label(l)).collect()
}

/// Opens a chart window for an instrument, or focuses the open one that
/// already shows it. Arguments: `{ symbol, exchange, interval? }`; `interval`
/// defaults to `5m` and must pass `is_chart_interval_code`.
///
/// Async on purpose: on Windows a window must not be built from a synchronous command.
#[tauri::command]
pub async fn open_chart_window(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    symbol: String,
    exchange: String,
    interval: Option<String>,
) -> AppResult<ChartWindowView> {
    let interval = validate_interval(interval.as_deref())?;
    let rec = state.instruments.resolve(&InstrumentRef { symbol, exchange })?;
    let entry = ChartWindowEntry { symbol: rec.symbol.clone(), exchange: rec.exchange.clone(), interval };
    let label = match state.chart_windows.plan_open(entry.clone(), &open_chart_labels(&app))? {
        OpenPlan::Reuse(view) => {
            if let Some(w) = app.get_webview_window(&view.label) {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            tracing::debug!(label = %view.label, "chart window focused");
            return Ok(view);
        }
        OpenPlan::Build(label) => label,
    };
    let built = WebviewWindowBuilder::new(&app, label.clone(), WebviewUrl::App("index.html".into()))
        .title(window_title(&entry.symbol, &entry.exchange, &entry.interval))
        .inner_size(1200.0, 760.0)
        .min_inner_size(640.0, 420.0)
        .resizable(true)
        .focused(true)
        .build();
    match built {
        Ok(_) => {
            state.chart_windows.mark_built(&label);
            tracing::info!(label = %label, symbol = %entry.symbol, exchange = %entry.exchange, "chart window opened");
            Ok(entry.view(&label, false))
        }
        Err(e) => {
            state.chart_windows.remove(&label);
            tracing::warn!(label = %label, error = %e, "chart window could not be opened");
            Err(AppError::internal("Could not open the chart window.").with_detail(e.to_string()))
        }
    }
}

fn not_a_chart_window() -> AppError {
    AppError::not_found("This window is not an open chart window.")
}

/// What the calling chart window should show. `notFound` when the caller is
/// not a registered chart window.
#[tauri::command]
pub async fn get_chart_window_init(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> AppResult<ChartWindowView> {
    state.chart_windows.get(window.label()).ok_or_else(not_a_chart_window)
}

/// The calling chart window reports what it shows now (after the user changed
/// symbol or interval in it). Arguments: `{ symbol, exchange, interval }`.
/// Updates the registry and the native title.
#[tauri::command]
pub async fn set_chart_window_instrument(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    symbol: String,
    exchange: String,
    interval: String,
) -> AppResult<ChartWindowView> {
    let label = window.label().to_string();
    if state.chart_windows.get(&label).is_none() {
        return Err(not_a_chart_window());
    }
    let interval = validate_interval(Some(&interval))?;
    let symbol = validate_field(&symbol)?;
    let exchange = validate_field(&exchange)?;
    // Use the master contract's spelling when the instrument resolves; a chart
    // may still show an instrument that left the master contract.
    let (symbol, exchange) = match state.instruments.resolve(&InstrumentRef { symbol: symbol.clone(), exchange: exchange.clone() }) {
        Ok(rec) => (rec.symbol, rec.exchange),
        Err(_) => (symbol, exchange),
    };
    let entry = ChartWindowEntry { symbol, exchange, interval };
    let view = state.chart_windows.update(&label, entry.clone()).ok_or_else(not_a_chart_window)?;
    if let Err(e) = window.set_title(&window_title(&entry.symbol, &entry.exchange, &entry.interval)) {
        tracing::warn!(label = %label, error = %e, "could not set the chart window title");
    }
    Ok(view)
}

/// Every open chart window, by label.
#[tauri::command]
pub async fn list_chart_windows(state: State<'_, AppState>) -> AppResult<Vec<ChartWindowView>> {
    Ok(state.chart_windows.list())
}
