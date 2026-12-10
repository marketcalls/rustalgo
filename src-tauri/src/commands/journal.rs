//! Journal commands (owner: AGENT STREAM). Spec section 13a.

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::JournalEntry;

/// Newest first. Arguments: `{ limit, beforeSeq? }`.
#[tauri::command]
pub async fn get_journal(
    state: State<'_, AppState>,
    limit: u32,
    before_seq: Option<i64>,
) -> AppResult<Vec<JournalEntry>> {
    state.journal.list(limit, before_seq).await
}
