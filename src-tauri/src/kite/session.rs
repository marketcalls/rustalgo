//! SessionActor and its handle (owner: AGENT KITE). Spec section 4 and startup
//! sequence step 3.
//!
//! The actor owns the session state machine (`loggedOut`, `loggingIn`,
//! `exchanging`, `unverified`, `active`, `expired`), the single
//! [`PendingLogin`](super::auth::PendingLogin), the expiry one-shot timer and the
//! generation counter. Every transition publishes `SessionChanged`; becoming
//! active publishes `SessionActivated { generation, origin }`; logout, expiry,
//! confirmed token rejection and credential changes publish `SessionEnded`.
//!
//! Readers (`view`, `auth`, `generation`) are lock-free snapshots, so other
//! modules never await the actor to read the session.
//!
//! No polling: the expiry is one one-shot timer at `expires_at`; an
//! `unverified` session retries only on a triggering event (user action or the
//! main window gaining focus, see [`SessionHandle::on_trigger`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use arc_swap::{ArcSwap, ArcSwapOption};
use tauri::AppHandle;

use crate::clock::SharedClock;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::events::EventBus;
use crate::secrets::Secrets;
use crate::types::{BrokerConfigView, SaveBrokerConfig, SessionView, Started};

use super::{KiteAuth, KiteClient};

/// Everything the session actor needs.
#[derive(Clone)]
pub struct SessionDeps {
    pub app: AppHandle,
    pub db: Db,
    pub bus: EventBus,
    pub clock: SharedClock,
    pub secrets: Secrets,
    pub kite: KiteClient,
}

/// Lock-free state shared between the actor and readers.
struct SessionShared {
    view: ArcSwap<SessionView>,
    auth: ArcSwapOption<KiteAuth>,
    generation: AtomicU64,
}

/// Cloneable handle to the session actor.
#[derive(Clone)]
pub struct SessionHandle {
    shared: Arc<SessionShared>,
    deps: SessionDeps,
}

impl SessionHandle {
    /// Creates the handle and starts the actor task. Does not touch the network;
    /// call [`SessionHandle::startup`] once the rest of the app is wired.
    pub fn spawn(deps: SessionDeps) -> SessionHandle {
        SessionHandle {
            shared: Arc::new(SessionShared {
                view: ArcSwap::from_pointee(SessionView::default()),
                auth: ArcSwapOption::empty(),
                generation: AtomicU64::new(0),
            }),
            deps,
        }
    }

    /// Current session as shown to the UI (no await).
    pub fn view(&self) -> SessionView {
        self.shared.view.load().as_ref().clone()
    }

    /// Current generation. Results computed under an older generation are discarded.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }

    /// Credentials for authenticated calls, only while `active`. Internal use
    /// only: never return this over IPC and never log it.
    pub fn auth(&self) -> AppResult<Arc<KiteAuth>> {
        self.shared.auth.load_full().ok_or_else(AppError::not_logged_in)
    }

    /// True while the session is `active`.
    pub fn is_active(&self) -> bool {
        self.shared.auth.load().is_some()
    }

    /// Startup session reuse (spec section 3 step 3): token present and not
    /// expired, then one `GET /user/profile` (10 s). Same user: `active` plus
    /// `SessionActivated { origin: reuse }`. 403 or `TokenException`: delete the
    /// token, `loggedOut`. Timeout, 429, 5xx, network: `unverified` (token kept).
    pub async fn startup(&self) -> AppResult<SessionView> {
        Err(AppError::not_implemented("session reuse at startup"))
    }

    /// Starts an interactive login: requires API key and secret, creates the
    /// pending login, opens the `kite-login` window. The outcome arrives as
    /// `session:changed` and `alert`.
    pub async fn start_login(&self) -> AppResult<Started> {
        Err(AppError::not_implemented("start_login"))
    }

    /// Called by the login window navigation handler with the redirect URL.
    /// Never blocks; the actor validates and exchanges in the background.
    pub fn deliver_redirect(&self, url: String) {
        let _ = url;
        tracing::warn!("deliver_redirect is not implemented yet");
    }

    /// Fallback: the user pasted the redirect URL. Same validation as
    /// [`SessionHandle::deliver_redirect`], but waits for the result.
    pub async fn complete_login_from_url(&self, url: String) -> AppResult<SessionView> {
        let _ = url;
        Err(AppError::not_implemented("complete_login_from_url"))
    }

    /// Closes the login window and drops the pending login.
    pub async fn cancel_login(&self) -> AppResult<SessionView> {
        Err(AppError::not_implemented("cancel_login"))
    }

    /// Stops the feed, calls `DELETE /session/token` (10 s), always clears the
    /// local token and session row, increments the generation, `loggedOut`.
    pub async fn logout(&self) -> AppResult<SessionView> {
        Err(AppError::not_implemented("logout"))
    }

    /// Broker configuration for the Settings page. The secret is reported only
    /// as set or not set.
    pub async fn broker_config(&self) -> AppResult<BrokerConfigView> {
        let settings = self.deps.db.broker_settings().await?;
        let secrets = self.deps.secrets.clone();
        let secret_set = tokio::task::spawn_blocking(move || secrets.has_api_secret()).await??;
        Ok(settings.view(secret_set))
    }

    /// Saves key, secret (blank keeps the saved value) and redirect URL.
    /// Changing key or secret while `active` requires `confirm_end_session` and
    /// ends the session (`SessionEnded { reason: credentialsChanged }`).
    pub async fn save_broker_config(&self, args: SaveBrokerConfig) -> AppResult<BrokerConfigView> {
        let _ = args;
        Err(AppError::not_implemented("save_broker_config"))
    }

    /// A REST call or the WebSocket handshake saw 403 or `TokenException` under
    /// `generation`. The actor confirms once with `/user/profile`, then ends the
    /// session (`expired`, alert "Your Kite session ended. Log in again.").
    pub fn report_token_rejected(&self, generation: u64) {
        let _ = generation;
        tracing::warn!("report_token_rejected is not implemented yet");
    }

    /// A triggering event (user action, main window focus). When `unverified`,
    /// retries the profile check once. Otherwise does nothing.
    pub fn on_trigger(&self) {}

    pub fn deps(&self) -> &SessionDeps {
        &self.deps
    }
}
