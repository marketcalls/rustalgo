//! Order commands (owner: AGENT KITE). Spec section 8. The mode is explicit in
//! every call; the router never reads the global mode.

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::{Mode, OrderChanges, OrderRequest, PlaceResult};

#[tauri::command]
pub async fn place_order(state: State<'_, AppState>, mode: Mode, order: OrderRequest) -> AppResult<PlaceResult> {
    state.orders.place(mode, order).await
}

#[tauri::command]
pub async fn modify_order(
    state: State<'_, AppState>,
    mode: Mode,
    order_id: String,
    changes: OrderChanges,
) -> AppResult<PlaceResult> {
    state.orders.modify(mode, order_id, changes).await
}

#[tauri::command]
pub async fn cancel_order(state: State<'_, AppState>, mode: Mode, order_id: String) -> AppResult<PlaceResult> {
    state.orders.cancel(mode, order_id).await
}
