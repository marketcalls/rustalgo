//! Master contract and symbol commands (owner: AGENT KITE).

use tauri::State;

use crate::error::AppResult;
use crate::kite::instruments::LoadOrigin;
use crate::state::AppState;
use crate::types::{InstrumentRef, InstrumentsStatus, MdMode, Started, SubscriptionOwner, SymbolRow};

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
    // The scan over about 127,000 rows is CPU work: keep it off the async workers.
    let instruments = state.instruments.clone();
    tokio::task::spawn_blocking(move || instruments.search(&query, exchange.as_deref(), limit)).await?
}

/// The default dashboard instrument (the nearest CRUDEOIL future), whatever
/// the user saved. The UI compares it with the shown instrument to offer
/// "Back to the default instrument".
#[tauri::command]
pub async fn get_default_dashboard_instrument(state: State<'_, AppState>) -> AppResult<SymbolRow> {
    state.instruments.default_dashboard_instrument()
}

#[tauri::command]
pub async fn get_dashboard_instrument(state: State<'_, AppState>) -> AppResult<SymbolRow> {
    state.instruments.dashboard_instrument().await
}

/// Saves the dashboard instrument chosen through search. Arguments:
/// `{ item: {symbol, exchange} | null }`; null goes back to the default
/// CRUDEOIL future. Returns the instrument the dashboard now shows. The
/// `dashboardView` subscription moves to it here, whatever the session state,
/// so no earlier dashboard instrument (for example the one subscribed by the
/// backend on `InstrumentsLoaded`) keeps streaming.
#[tauri::command]
pub async fn set_dashboard_instrument(
    state: State<'_, AppState>,
    item: Option<InstrumentRef>,
) -> AppResult<SymbolRow> {
    let row = state.instruments.set_dashboard_instrument(item).await?;
    state.market.release_owner_now(&SubscriptionOwner::DashboardView);
    let shown = InstrumentRef { symbol: row.symbol.clone(), exchange: row.exchange.clone() };
    if let Err(e) = state.market.subscribe_now(vec![shown], MdMode::Full, SubscriptionOwner::DashboardView) {
        tracing::info!(error = %e, "the new dashboard instrument could not be subscribed");
    }
    Ok(row)
}
