//! Books commands (owner: AGENT KITE). Spec section 7.

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::{BookSnapshot, BookView, Mode, Started};

#[tauri::command]
pub async fn get_book(state: State<'_, AppState>, mode: Mode, view: BookView) -> AppResult<BookSnapshot> {
    state.books.get(mode, view).await
}

/// The user's Refresh button. Results arrive as `books:snapshot`.
#[tauri::command]
pub async fn refresh_books(
    state: State<'_, AppState>,
    mode: Mode,
    views: Option<Vec<BookView>>,
) -> AppResult<Started> {
    state.books.refresh(mode, views).await
}
