//! Market data commands (owner: AGENT STREAM).

use tauri::State;

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::types::{
    Candle, HistoryInterval, InstrumentRef, LtpView, MdMode, MdStatus, QuoteView, SubscriptionOwner, SubscriptionView,
    TickView,
};

/// Arguments: `{ items: [{symbol, exchange}], mode, owner }`.
#[tauri::command]
pub async fn md_subscribe(
    state: State<'_, AppState>,
    items: Vec<InstrumentRef>,
    mode: MdMode,
    owner: SubscriptionOwner,
) -> AppResult<Vec<SubscriptionView>> {
    if !owner.ui_allowed() {
        return Err(AppError::validation("The UI cannot subscribe on behalf of a paper order."));
    }
    state.market.subscribe(items, mode, owner).await
}

#[tauri::command]
pub async fn md_unsubscribe(
    state: State<'_, AppState>,
    items: Vec<InstrumentRef>,
    owner: SubscriptionOwner,
) -> AppResult<Vec<SubscriptionView>> {
    if !owner.ui_allowed() {
        return Err(AppError::validation("The UI cannot unsubscribe on behalf of a paper order."));
    }
    state.market.unsubscribe(items, owner).await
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
