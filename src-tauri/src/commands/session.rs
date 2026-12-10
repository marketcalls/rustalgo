//! Session and broker configuration commands (owner: AGENT KITE).

use tauri::State;

use crate::error::AppResult;
use crate::state::AppState;
use crate::types::{BrokerConfigView, SaveBrokerConfig, SessionView, Started};

#[tauri::command]
pub async fn get_broker_config(state: State<'_, AppState>) -> AppResult<BrokerConfigView> {
    state.session.broker_config().await
}

/// Arguments: `{ apiKey?, apiSecret?, redirectUrl, confirmEndSession? }`.
#[tauri::command]
pub async fn save_broker_config(
    state: State<'_, AppState>,
    api_key: Option<String>,
    api_secret: Option<String>,
    redirect_url: String,
    confirm_end_session: Option<bool>,
) -> AppResult<BrokerConfigView> {
    state.session.save_broker_config(SaveBrokerConfig { api_key, api_secret, redirect_url, confirm_end_session }).await
}

#[tauri::command]
pub async fn start_login(state: State<'_, AppState>) -> AppResult<Started> {
    state.session.start_login().await
}

#[tauri::command]
pub async fn complete_login_from_url(state: State<'_, AppState>, url: String) -> AppResult<SessionView> {
    state.session.complete_login_from_url(url).await
}

#[tauri::command]
pub async fn cancel_login(state: State<'_, AppState>) -> AppResult<SessionView> {
    state.session.cancel_login().await
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> AppResult<SessionView> {
    state.session.logout().await
}

#[tauri::command]
pub async fn get_session(state: State<'_, AppState>) -> AppResult<SessionView> {
    Ok(state.session.view())
}
