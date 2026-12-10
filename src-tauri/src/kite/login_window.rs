//! The `kite-login` webview window (owner: AGENT KITE). Spec section 4 step 2.
//!
//! The window loads the Kite login page. It has no capability, so it has no
//! IPC access. Its `on_navigation` handler watches every navigation: when the
//! URL starts with the configured redirect URL it cancels the navigation
//! (returns false), closes the window from a spawned task, and hands the URL to
//! the session actor. Any other URL is allowed.

use tauri::AppHandle;
use url::Url;

use crate::error::{AppError, AppResult};

/// Window label. Must not appear in any capability file.
pub const LOGIN_WINDOW_LABEL: &str = "kite-login";

/// Opens (or focuses) the login window at `login_url`. `on_redirect` receives
/// the full redirect URL exactly once; it must not block.
pub fn open(
    app: &AppHandle,
    login_url: Url,
    redirect_url: String,
    on_redirect: Box<dyn Fn(String) + Send + Sync + 'static>,
) -> AppResult<()> {
    let _ = (app, login_url, redirect_url, on_redirect);
    Err(AppError::not_implemented("Kite login window"))
}

/// Closes the login window if it is open. Safe to call at any time.
pub fn close(app: &AppHandle) {
    let _ = app;
}
