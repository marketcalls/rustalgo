//! Paper account commands (owner: AGENT STREAM). Spec section 9.

use tauri::State;

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::types::PaperAccountView;

#[tauri::command]
pub async fn get_paper_account(state: State<'_, AppState>) -> AppResult<PaperAccountView> {
    state.paper.account().await
}

/// Arguments: `{ capitalPaise }`.
#[tauri::command]
pub async fn reset_paper_account(state: State<'_, AppState>, capital_paise: i64) -> AppResult<PaperAccountView> {
    if capital_paise <= 0 {
        return Err(AppError::validation("Paper capital must be more than zero."));
    }
    state.paper.reset(capital_paise).await
}
