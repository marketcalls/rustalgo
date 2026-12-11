//! Watchlist commands (charts spec section 4.6). Every write is one
//! transaction through `Db::write`; every command returns the new state, so no
//! event is emitted (the Watchlist page lives in the main window only).

use tauri::State;

use crate::db::watchlists as store;
use crate::error::AppResult;
use crate::state::AppState;
use crate::types::{InstrumentRef, WatchlistSummary, WatchlistView};

/// Runs the pending CRUDEOIL seed (charts spec 4.6). A failure is logged and
/// never fails the command that triggered it.
async fn apply_pending_watchlist_seed(state: &AppState) {
    let index = state.instruments.index();
    match store::run_pending_seed(&state.db, &index, state.clock.as_ref()).await {
        Ok(true) => tracing::info!("watchlist seed added the current CRUDEOIL future"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "watchlist seed failed"),
    }
}

/// Every watchlist, ordered by position.
#[tauri::command]
pub async fn list_watchlists(state: State<'_, AppState>) -> AppResult<Vec<WatchlistSummary>> {
    apply_pending_watchlist_seed(&state).await;
    state.db.read(store::list).await
}

/// One watchlist with its items resolved against the current master contract.
/// Arguments: `{ id }`.
#[tauri::command]
pub async fn get_watchlist(state: State<'_, AppState>, id: i64) -> AppResult<WatchlistView> {
    apply_pending_watchlist_seed(&state).await;
    let list = state.db.read(move |c| store::load(c, id)).await?;
    Ok(store::to_view(list, &state.instruments.index()))
}

/// Arguments: `{ name }`. The new list is appended last.
#[tauri::command]
pub async fn create_watchlist(state: State<'_, AppState>, name: String) -> AppResult<WatchlistSummary> {
    let now = state.clock.now_utc_ms();
    state.db.write(move |tx| store::create(tx, &name, now)).await
}

/// Arguments: `{ id, name }`.
#[tauri::command]
pub async fn rename_watchlist(state: State<'_, AppState>, id: i64, name: String) -> AppResult<WatchlistSummary> {
    let now = state.clock.now_utc_ms();
    state.db.write(move |tx| store::rename(tx, id, &name, now)).await
}

/// Arguments: `{ id }`. Returns the remaining lists. The last list cannot be deleted.
#[tauri::command]
pub async fn delete_watchlist(state: State<'_, AppState>, id: i64) -> AppResult<Vec<WatchlistSummary>> {
    state.db.write(move |tx| store::delete(tx, id)).await
}

/// Arguments: `{ ids }`, every watchlist id exactly once.
#[tauri::command]
pub async fn reorder_watchlists(state: State<'_, AppState>, ids: Vec<i64>) -> AppResult<Vec<WatchlistSummary>> {
    state.db.write(move |tx| store::reorder_lists(tx, &ids)).await
}

/// Arguments: `{ watchlistId, item: { symbol, exchange } }`. The instrument
/// must resolve in the current master contract; the resolved symbol and
/// exchange are stored.
#[tauri::command]
pub async fn add_watchlist_item(
    state: State<'_, AppState>,
    watchlist_id: i64,
    item: InstrumentRef,
) -> AppResult<WatchlistView> {
    let rec = state.instruments.resolve(&item)?;
    let item = rec.instrument_ref();
    let now = state.clock.now_utc_ms();
    let list = state.db.write(move |tx| store::add_item(tx, watchlist_id, &item, now)).await?;
    Ok(store::to_view(list, &state.instruments.index()))
}

/// Arguments: `{ watchlistId, itemId }`.
#[tauri::command]
pub async fn remove_watchlist_item(
    state: State<'_, AppState>,
    watchlist_id: i64,
    item_id: i64,
) -> AppResult<WatchlistView> {
    let now = state.clock.now_utc_ms();
    let list = state.db.write(move |tx| store::remove_item(tx, watchlist_id, item_id, now)).await?;
    Ok(store::to_view(list, &state.instruments.index()))
}

/// Arguments: `{ watchlistId, itemIds }`, every item id of the list exactly once.
#[tauri::command]
pub async fn reorder_watchlist_items(
    state: State<'_, AppState>,
    watchlist_id: i64,
    item_ids: Vec<i64>,
) -> AppResult<WatchlistView> {
    let now = state.clock.now_utc_ms();
    let list = state.db.write(move |tx| store::reorder_items(tx, watchlist_id, &item_ids, now)).await?;
    Ok(store::to_view(list, &state.instruments.index()))
}
