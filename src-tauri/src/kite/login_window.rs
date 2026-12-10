//! The `kite-login` webview window (owner: AGENT KITE). Spec section 4 step 2.
//!
//! The window loads the Kite login page. It has no capability, so it has no
//! IPC access. Its `on_navigation` handler watches every navigation: when the
//! URL matches the configured redirect URL it cancels the navigation
//! (returns false), closes the window from a spawned task, and hands the URL to
//! the session actor. Otherwise only https pages on Zerodha and Kite hosts may
//! load; every other navigation (other sites, `file:`, the app's own
//! origins) is refused, so the window never becomes a general browser.
//!
//! The window is private (WebView2 InPrivate): the Kite web session cookies
//! are kept in memory only and vanish when the window closes, so no Kite web
//! session is left on disk outside the credential store.
//!
//! The redirect URL is never loaded, so nothing needs to listen on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use url::Url;

use crate::error::{AppError, AppResult};

use super::auth::is_redirect;

/// Window label. Must not appear in any capability file.
pub const LOGIN_WINDOW_LABEL: &str = "kite-login";

/// True for `zerodha.com`, `kite.trade` and their sub domains.
pub fn is_kite_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    ["zerodha.com", "kite.trade"].iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// Pages the login window may load besides the redirect.
pub fn is_allowed_login_page(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(is_kite_host)
}

/// Opens (or reuses and focuses) the login window at `login_url`.
/// `on_redirect` receives the full redirect URL exactly once per window; it
/// must not block. `on_closed` runs when the window is destroyed (by the user
/// or by the app).
pub fn open(
    app: &AppHandle,
    login_url: Url,
    redirect_url: String,
    on_redirect: Box<dyn Fn(String) + Send + Sync + 'static>,
    on_closed: Box<dyn Fn() + Send + Sync + 'static>,
) -> AppResult<()> {
    // A window left from an earlier attempt is closed first so the new one
    // gets fresh handlers bound to the new pending login.
    if let Some(w) = app.get_webview_window(LOGIN_WINDOW_LABEL) {
        let _ = w.destroy();
    }

    let fired = Arc::new(AtomicBool::new(false));
    let app_for_nav = app.clone();
    let window = WebviewWindowBuilder::new(app, LOGIN_WINDOW_LABEL, WebviewUrl::External(login_url))
        .title("Kite login")
        .inner_size(520.0, 760.0)
        .resizable(true)
        .focused(true)
        // InPrivate: nothing of the Kite web session is written to disk.
        .incognito(true)
        .on_navigation(move |url| {
            if !is_redirect(url.as_str(), &redirect_url) {
                let allowed = is_allowed_login_page(url);
                if !allowed {
                    tracing::info!(scheme = url.scheme(), host = url.host_str().unwrap_or(""), "login window navigation refused");
                }
                return allowed;
            }
            if !fired.swap(true, Ordering::SeqCst) {
                on_redirect(url.to_string());
                let app = app_for_nav.clone();
                tauri::async_runtime::spawn(async move { close(&app) });
            }
            false
        })
        .build()
        .map_err(|e| AppError::internal("Could not open the Kite login window.").with_detail(e.to_string()))?;

    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            on_closed();
        }
    });
    Ok(())
}

/// Closes the login window if it is open. Safe to call at any time.
pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LOGIN_WINDOW_LABEL) {
        if let Err(e) = w.destroy() {
            tracing::debug!(error = %e, "closing the login window failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kite_pages_load_in_the_login_window() {
        let ok = |u: &str| is_allowed_login_page(&Url::parse(u).unwrap());
        assert!(ok("https://kite.zerodha.com/connect/login?v=3&api_key=x"));
        assert!(ok("https://zerodha.com/open-account"));
        assert!(ok("https://kite.trade/docs"));
        assert!(!ok("http://kite.zerodha.com/connect/login"));
        assert!(!ok("https://evil.example/zerodha.com"));
        assert!(!ok("https://notzerodha.com/"));
        assert!(!ok("file:///C:/Windows/win.ini"));
        assert!(!ok("http://tauri.localhost/"));
    }
}
