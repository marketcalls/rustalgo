//! Market data commands (owner: AGENT STREAM).

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::{
    check_ui_owner, Candle, ChartBars, HistoryInterval, InstrumentRef, LtpView, MdMode, MdStatus, QuoteView,
    SubscriptionOwner, SubscriptionView, TickView,
};

/// Arguments: `{ items: [{symbol, exchange}], mode, owner }`. The owner must
/// belong to the calling window (`check_ui_owner`).
#[tauri::command]
pub async fn md_subscribe(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    items: Vec<InstrumentRef>,
    mode: MdMode,
    owner: SubscriptionOwner,
) -> AppResult<Vec<SubscriptionView>> {
    check_ui_owner(&owner, window.label())?;
    state.market.subscribe(items, mode, owner).await
}

/// Arguments: `{ items, owner }`. Same owner check as `md_subscribe`.
#[tauri::command]
pub async fn md_unsubscribe(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    items: Vec<InstrumentRef>,
    owner: SubscriptionOwner,
) -> AppResult<Vec<SubscriptionView>> {
    check_ui_owner(&owner, window.label())?;
    state.market.unsubscribe(items, owner).await
}

/// Removes one owner from every token. Arguments: `{ owner }`. Same owner
/// check as `md_subscribe`.
#[tauri::command]
pub async fn md_release_owner(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    owner: SubscriptionOwner,
) -> AppResult<()> {
    check_ui_owner(&owner, window.label())?;
    state.market.release_owner(owner).await
}

/// Removes every `ChartView` owner whose window is the caller, and `Watchlist`
/// when the caller is `main`. The frontend calls it once when a window's event
/// pipeline starts, so owners left by a reloaded webview are released.
#[tauri::command]
pub async fn md_release_window_owners(window: tauri::WebviewWindow, state: State<'_, AppState>) -> AppResult<()> {
    state.market.release_window_owners(window.label());
    Ok(())
}

/// Chart history over `[fromMs, toMs]` (UTC epoch ms), split into Kite-sized
/// requests (at most 10, 3 per second). Arguments:
/// `{ symbol, exchange, interval, fromMs, toMs }`; `interval` is a Kite word.
#[tauri::command]
pub async fn get_chart_bars(
    state: State<'_, AppState>,
    symbol: String,
    exchange: String,
    interval: HistoryInterval,
    from_ms: i64,
    to_ms: i64,
) -> AppResult<ChartBars> {
    state.market.chart_bars(InstrumentRef { symbol, exchange }, interval, from_ms, to_ms).await
}

#[tauri::command]
pub async fn get_md_status(state: State<'_, AppState>) -> AppResult<MdStatus> {
    Ok(state.market.status())
}

#[tauri::command]
pub async fn get_latest_ticks(state: State<'_, AppState>, items: Vec<InstrumentRef>) -> AppResult<Vec<TickView>> {
    state.market.latest_ticks(&items)
}

#[tauri::command]
pub async fn get_quotes(state: State<'_, AppState>, items: Vec<InstrumentRef>) -> AppResult<Vec<QuoteView>> {
    state.market.quotes(items).await
}

#[tauri::command]
pub async fn get_ltp(state: State<'_, AppState>, items: Vec<InstrumentRef>) -> AppResult<Vec<LtpView>> {
    state.market.ltp(items).await
}

/// `from` and `to` are IST `YYYY-MM-DD HH:MM:SS`.
#[tauri::command]
pub async fn get_history(
    state: State<'_, AppState>,
    symbol: String,
    exchange: String,
    interval: HistoryInterval,
    from: String,
    to: String,
) -> AppResult<Vec<Candle>> {
    state.market.history(InstrumentRef { symbol, exchange }, interval, from, to).await
}
