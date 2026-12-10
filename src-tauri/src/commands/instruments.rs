//! Master contract and symbol commands (owner: AGENT KITE).

use tauri::State;

use crate::error::AppResult;
use crate::kite::instruments::LoadOrigin;
use crate::state::AppState;
use crate::types::{InstrumentsStatus, Started, SymbolRow};

#[tauri::command]
pub async fn get_instruments_status(state: State<'_, AppState>) -> AppResult<InstrumentsStatus> {
    Ok(state.instruments.status())
}

/// `Download now`. `force` ignores freshness (the button always forces).
#[tauri::command]
pub async fn download_instruments(state: State<'_, AppState>, force: Option<bool>) -> AppResult<Started> {
    state.instruments.download(LoadOrigin::Manual, force.unwrap_or(true)).await
}

#[tauri::command]
pub async fn search_symbols(
    state: State<'_, AppState>,
    query: String,
    exchange: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<SymbolRow>> {
    state.instruments.search(&query, exchange.as_deref(), limit)
}

#[tauri::command]
pub async fn get_dashboard_instrument(state: State<'_, AppState>) -> AppResult<SymbolRow> {
    state.instruments.dashboard_instrument().await
}
