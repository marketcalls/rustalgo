//! Mode commands (owner: AGENT STREAM). Spec section 10.

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::Mode;

#[tauri::command]
pub async fn get_mode(state: State<'_, AppState>) -> AppResult<Mode> {
    Ok(state.mode.get())
}

/// Arguments: `{ target, expectedCurrent }`. The UI waits for the reply (no
/// optimistic update) and confirms before switching to LIVE.
#[tauri::command]
pub async fn set_mode(state: State<'_, AppState>, target: Mode, expected_current: Mode) -> AppResult<Mode> {
    state.mode.set(target, expected_current)
}
