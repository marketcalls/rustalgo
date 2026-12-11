//! Tauri commands (spec section 12). Thin wrappers: each one delegates to a
//! handle in `AppState` and returns `AppResult<T>` (errors serialise as
//! `{ kind, message, detail? }`). Arguments arrive in camelCase from JavaScript.
//!
//! Ownership: `session`, `instruments`, `books`, `orders` belong to AGENT KITE;
//! `market`, `mode`, `paper`, `journal` belong to AGENT STREAM; this file
//! (`get_app_snapshot`) is shared foundation. Release 1.0.1 adds `charts`
//! (pop-out chart windows) and `watchlists`.

pub mod books;
pub mod charts;
pub mod instruments;
pub mod journal;
pub mod market;
pub mod mode;
pub mod orders;
pub mod paper;
pub mod session;
pub mod watchlists;

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::AppSnapshot;

/// Everything the UI needs after it has subscribed to all events.
/// `lastSeq` is read first so no change can fall between it and the state read.
#[tauri::command]
pub async fn get_app_snapshot(state: State<'_, AppState>) -> AppResult<AppSnapshot> {
    let last_seq = state.bus.last_seq();
    Ok(AppSnapshot {
        session: state.session.view(),
        instruments: state.instruments.status(),
        md: state.market.status(),
        mode: state.mode.get(),
        broker_config: state.session.broker_config().await?,
        last_seq,
    })
}
