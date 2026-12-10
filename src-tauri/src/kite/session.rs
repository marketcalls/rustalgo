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
//! The actor processes one message at a time. Network work (token exchange,
//! profile checks) runs in spawned tasks that report back with the generation
//! they started under; a result from an older generation is discarded, so a
//! logout or credential change during the exchange wins.
//!
//! No polling: the expiry is one one-shot timer at `expires_at`; an
//! `unverified` session retries only on a triggering event (user action or the
//! main window gaining focus, see [`SessionHandle::on_trigger`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use arc_swap::{ArcSwap, ArcSwapOption};
use rusqlite::{params, Connection, OptionalExtension};
use tauri::AppHandle;
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

use crate::clock::{next_6am_ist_after, SharedClock};
use crate::db::settings::{self, keys};
use crate::db::Db;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::events::{ActivationOrigin, AppEvent, EventBus, SessionEndReason};
use crate::secrets::Secrets;
use crate::types::{BrokerConfigView, SaveBrokerConfig, SessionState, SessionView, Severity, Started};

use super::auth::{self, PendingLogin};
use super::client::KiteError;
use super::login_window;
use super::rest::{KiteProfile, KiteSessionData};
use super::{KiteAuth, KiteClient};

/// Message shown when the token was rejected mid-day.
pub const SESSION_ENDED_MESSAGE: &str = "Your Kite session ended. Log in again.";
/// Message shown when the 06:00 IST expiry passed.
pub const SESSION_EXPIRED_MESSAGE: &str = "Your Kite session ended at 06:00 IST, as it does every day. Log in again.";
/// Detail used when a credential change needs confirmation.
pub const CONFIRM_END_SESSION_DETAIL: &str = "confirmEndSession";

/// `expires_at` for a token exchanged at `exchange_ms`: the first 06:00 IST
/// strictly after the exchange instant (kite user.md).
pub fn session_expires_at(exchange_ms: i64) -> i64 {
    next_6am_ist_after(exchange_ms)
}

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

type ViewReply = oneshot::Sender<AppResult<SessionView>>;

/// Messages to the actor.
enum Msg {
    Startup { reply: ViewReply },
    StartLogin { reply: oneshot::Sender<AppResult<Started>> },
    Redirect { url: String, reply: Option<ViewReply> },
    LoginWindowClosed { attempt: u64 },
    CancelLogin { reply: ViewReply },
    Logout { reply: ViewReply },
    SaveConfig { args: SaveBrokerConfig, reply: oneshot::Sender<AppResult<BrokerConfigView>> },
    /// `verdict` (feed handshake only) receives `true` when the profile check
    /// passed and `false` when it failed.
    TokenRejected { generation: u64, verdict: Option<oneshot::Sender<bool>> },
    Trigger,
    ExpiryDue { generation: u64 },
    ExchangeDone { epoch: u64, api_key: String, result: Result<KiteSessionData, ExchangeError> },
    VerifyDone { epoch: u64, result: Result<KiteProfile, KiteError> },
    ConfirmDone { generation: u64, result: Result<KiteProfile, KiteError> },
}

/// Failure of the token exchange task.
enum ExchangeError {
    Local(AppError),
    Kite(KiteError),
}

/// The `kite_session` row.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionRow {
    user_id: String,
    user_name: Option<String>,
    user_shortname: Option<String>,
    email: Option<String>,
    broker: Option<String>,
    exchanges: Vec<String>,
    products: Vec<String>,
    order_types: Vec<String>,
    login_time: Option<String>,
    created_at_ms: i64,
    expires_at_ms: i64,
    generation: u64,
}

fn read_session_row(conn: &Connection) -> AppResult<Option<SessionRow>> {
    let row = conn
        .query_row(
            "SELECT user_id, user_name, user_shortname, email, broker, exchanges_json, products_json,
                    order_types_json, login_time, created_at_ms, expires_at_ms, generation
             FROM kite_session WHERE id = 1",
            [],
            |r| {
                let list = |s: String| serde_json::from_str::<Vec<String>>(&s).unwrap_or_default();
                Ok(SessionRow {
                    user_id: r.get(0)?,
                    user_name: r.get(1)?,
                    user_shortname: r.get(2)?,
                    email: r.get(3)?,
                    broker: r.get(4)?,
                    exchanges: list(r.get(5)?),
                    products: list(r.get(6)?),
                    order_types: list(r.get(7)?),
                    login_time: r.get(8)?,
                    created_at_ms: r.get(9)?,
                    expires_at_ms: r.get(10)?,
                    generation: r.get::<_, i64>(11)?.max(0) as u64,
                })
            },
        )
        .optional()?;
    Ok(row)
}

fn write_session_row(conn: &Connection, row: &SessionRow) -> AppResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO kite_session
           (id, user_id, user_name, user_shortname, email, broker, exchanges_json, products_json, order_types_json,
            login_time, created_at_ms, expires_at_ms, generation)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            row.user_id,
            row.user_name,
            row.user_shortname,
            row.email,
            row.broker,
            serde_json::to_string(&row.exchanges)?,
            serde_json::to_string(&row.products)?,
            serde_json::to_string(&row.order_types)?,
            row.login_time,
            row.created_at_ms,
            row.expires_at_ms,
            row.generation as i64
        ],
    )?;
    Ok(())
}

fn delete_session_row(conn: &Connection) -> AppResult<()> {
    conn.execute("DELETE FROM kite_session", [])?;
    Ok(())
}

impl SessionRow {
    fn view(&self, state: SessionState, generation: u64, message: Option<String>) -> SessionView {
        SessionView {
            state,
            user_id: Some(self.user_id.clone()),
            user_name: self.user_name.clone(),
            user_shortname: self.user_shortname.clone(),
            email: self.email.clone(),
            broker: self.broker.clone(),
            exchanges: self.exchanges.clone(),
            products: self.products.clone(),
            order_types: self.order_types.clone(),
            login_time: self.login_time.clone(),
            expires_at_ms: Some(self.expires_at_ms),
            generation,
            message,
        }
    }

    fn apply_profile(&mut self, p: &KiteProfile) {
        self.user_name = p.user_name.clone().or(self.user_name.take());
        self.user_shortname = p.user_shortname.clone().or(self.user_shortname.take());
        self.email = p.email.clone().or(self.email.take());
        self.broker = p.broker.clone().or(self.broker.take());
        if !p.exchanges.is_empty() {
            self.exchanges = p.exchanges.clone();
        }
        if !p.products.is_empty() {
            self.products = p.products.clone();
        }
        if !p.order_types.is_empty() {
            self.order_types = p.order_types.clone();
        }
    }
}

/// Cloneable handle to the session actor.
#[derive(Clone)]
pub struct SessionHandle {
    shared: Arc<SessionShared>,
    deps: SessionDeps,
    tx: mpsc::UnboundedSender<Msg>,
}

impl SessionHandle {
    /// Creates the handle and starts the actor task. Does not touch the network;
    /// call [`SessionHandle::startup`] once the rest of the app is wired.
    pub fn spawn(deps: SessionDeps) -> SessionHandle {
        let (tx, rx) = mpsc::unbounded_channel();
        let handle = SessionHandle {
            shared: Arc::new(SessionShared {
                view: ArcSwap::from_pointee(SessionView::default()),
                auth: ArcSwapOption::empty(),
                generation: AtomicU64::new(0),
            }),
            deps,
            tx,
        };
        let actor = Actor::new(handle.clone());
        tauri::async_runtime::spawn(actor.run(rx));
        handle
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

    fn send(&self, msg: Msg) -> AppResult<()> {
        self.tx.send(msg).map_err(|_| AppError::internal("The session service stopped. Restart the app."))
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<AppResult<T>>) -> Msg) -> AppResult<T> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply))?;
        rx.await.map_err(|_| AppError::internal("The session service stopped. Restart the app."))?
    }

    /// Startup session reuse (spec section 3 step 3): token present and not
    /// expired, then one `GET /user/profile` (10 s). Same user: `active` plus
    /// `SessionActivated { origin: reuse }`. 403 or `TokenException`: delete the
    /// token, `loggedOut`. Timeout, 429, 5xx, network: `unverified` (token kept).
    pub async fn startup(&self) -> AppResult<SessionView> {
        self.ask(|reply| Msg::Startup { reply }).await
    }

    /// Starts an interactive login: requires API key and secret, creates the
    /// pending login, opens the `kite-login` window. The outcome arrives as
    /// `session:changed` and `alert`.
    pub async fn start_login(&self) -> AppResult<Started> {
        self.ask(|reply| Msg::StartLogin { reply }).await
    }

    /// Called by the login window navigation handler with the redirect URL.
    /// Never blocks; the actor validates and exchanges in the background.
    pub fn deliver_redirect(&self, url: String) {
        let _ = self.send(Msg::Redirect { url, reply: None });
    }

    /// Fallback: the user pasted the redirect URL. Same validation as
    /// [`SessionHandle::deliver_redirect`], but waits for the result.
    pub async fn complete_login_from_url(&self, url: String) -> AppResult<SessionView> {
        self.ask(|reply| Msg::Redirect { url, reply: Some(reply) }).await
    }

    /// Closes the login window and drops the pending login.
    pub async fn cancel_login(&self) -> AppResult<SessionView> {
        self.ask(|reply| Msg::CancelLogin { reply }).await
    }

    /// Stops the feed, calls `DELETE /session/token` (10 s), always clears the
    /// local token and session row, increments the generation, `loggedOut`.
    pub async fn logout(&self) -> AppResult<SessionView> {
        self.ask(|reply| Msg::Logout { reply }).await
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
    /// Changing key or secret while a session exists requires
    /// `confirm_end_session` and ends the session
    /// (`SessionEnded { reason: credentialsChanged }`). Without the
    /// confirmation the call fails with kind `validation` and detail
    /// `confirmEndSession`.
    pub async fn save_broker_config(&self, args: SaveBrokerConfig) -> AppResult<BrokerConfigView> {
        self.ask(|reply| Msg::SaveConfig { args, reply }).await
    }

    /// A REST call or the WebSocket handshake saw 403 or `TokenException` under
    /// `generation`. The actor confirms once with `/user/profile`, then ends the
    /// session (`expired`, alert "Your Kite session ended. Log in again.").
    pub fn report_token_rejected(&self, generation: u64) {
        let _ = self.send(Msg::TokenRejected { generation, verdict: None });
    }

    /// The WebSocket handshake was refused with 403 under `generation`. Same
    /// check as [`SessionHandle::report_token_rejected`], but the feed learns
    /// the verdict: `true` means the token is valid and Kite refuses the socket
    /// for another reason (for example the 3 connection limit), so the feed
    /// stops retrying. Once a generation is confirmed valid after a feed
    /// refusal, later feed refusals of that generation get `true` without
    /// another profile call. The receiver is dropped when the check is moot.
    pub fn report_feed_rejected(&self, generation: u64) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        let _ = self.send(Msg::TokenRejected { generation, verdict: Some(tx) });
        rx
    }

    /// A triggering event (user action, main window focus). When `unverified`,
    /// retries the profile check once. When `active` past `expires_at` (for
    /// example after the computer slept through 06:00 IST), expires the session.
    /// Otherwise does nothing.
    pub fn on_trigger(&self) {
        let _ = self.send(Msg::Trigger);
    }

    pub fn deps(&self) -> &SessionDeps {
        &self.deps
    }
}

/// Actor state. Only the actor task touches it.
struct Actor {
    h: SessionHandle,
    /// The `kite_session` row behind the current view (active or unverified).
    row: Option<SessionRow>,
    /// Stored credentials kept while `unverified` (not exposed through `auth`).
    stored: Option<Arc<KiteAuth>>,
    pending: Option<PendingLogin>,
    /// View to return to when a login attempt ends without success.
    resting: SessionView,
    /// Increments on every login attempt start, cancel, logout and credential
    /// change; results of spawned tasks from an older epoch are discarded.
    epoch: u64,
    /// Login window attempt counter (window close events carry it).
    attempt: u64,
    exchange_waiters: Vec<ViewReply>,
    startup_waiters: Vec<ViewReply>,
    verify_in_flight: bool,
    confirm_in_flight: bool,
    /// Feed refusals waiting for the profile check in flight.
    confirm_waiters: Vec<oneshot::Sender<bool>>,
    /// Generation whose profile check passed after a feed refusal.
    feed_confirmed_valid: Option<u64>,
    expiry_timer: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl Actor {
    fn new(h: SessionHandle) -> Self {
        Self {
            h,
            row: None,
            stored: None,
            pending: None,
            resting: SessionView::default(),
            epoch: 0,
            attempt: 0,
            exchange_waiters: Vec::new(),
            startup_waiters: Vec::new(),
            verify_in_flight: false,
            confirm_in_flight: false,
            confirm_waiters: Vec::new(),
            feed_confirmed_valid: None,
            expiry_timer: None,
        }
    }

    fn deps(&self) -> &SessionDeps {
        &self.h.deps
    }

    fn now(&self) -> i64 {
        self.deps().clock.now_utc_ms()
    }

    fn generation(&self) -> u64 {
        self.h.generation()
    }

    fn bump_generation(&self) -> u64 {
        self.h.shared.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn state(&self) -> SessionState {
        self.h.shared.view.load().state
    }

    /// Stores and publishes a new view.
    fn set_view(&self, view: SessionView) {
        self.h.shared.view.store(Arc::new(view.clone()));
        self.deps().bus.publish_global(AppEvent::SessionChanged(view));
    }

    fn logged_out_view(&self, message: Option<String>) -> SessionView {
        SessionView { state: SessionState::LoggedOut, generation: self.generation(), message, ..Default::default() }
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        while let Some(msg) = rx.recv().await {
            self.handle(msg).await;
        }
        tracing::info!("session actor stopped");
    }

    async fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Startup { reply } => self.on_startup(reply).await,
            Msg::StartLogin { reply } => {
                let r = self.on_start_login().await;
                let _ = reply.send(r);
            }
            Msg::Redirect { url, reply } => self.on_redirect(url, reply).await,
            Msg::LoginWindowClosed { attempt } => self.on_window_closed(attempt),
            Msg::CancelLogin { reply } => {
                let r = self.on_cancel_login();
                let _ = reply.send(r);
            }
            Msg::Logout { reply } => {
                let r = self.on_logout().await;
                let _ = reply.send(r);
            }
            Msg::SaveConfig { args, reply } => {
                let r = self.on_save_config(args).await;
                let _ = reply.send(r);
            }
            Msg::TokenRejected { generation, verdict } => self.on_token_rejected(generation, verdict),
            Msg::Trigger => self.on_trigger().await,
            Msg::ExpiryDue { generation } => self.on_expiry(generation).await,
            Msg::ExchangeDone { epoch, api_key, result } => self.on_exchange_done(epoch, api_key, result).await,
            Msg::VerifyDone { epoch, result } => self.on_verify_done(epoch, result).await,
            Msg::ConfirmDone { generation, result } => self.on_confirm_done(generation, result).await,
        }
    }

    // ------------------------------------------------------------------
    // Persistence helpers (keyring calls block: run them off the async threads)
    // ------------------------------------------------------------------

    async fn secrets_call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Secrets) -> AppResult<T> + Send + 'static,
    ) -> AppResult<T> {
        let secrets = self.deps().secrets.clone();
        tokio::task::spawn_blocking(move || f(&secrets)).await?
    }

    /// Deletes the stored token and the session row. Errors are logged.
    async fn clear_stored_session(&mut self) {
        self.stored = None;
        self.row = None;
        if let Err(e) = self.secrets_call(|s| s.delete_access_token()).await {
            tracing::warn!(error = %e, "could not delete the saved access token");
        }
        if let Err(e) = self.deps().db.write(|tx| delete_session_row(tx)).await {
            tracing::warn!(error = %e, "could not delete the saved session row");
        }
    }

    fn cancel_expiry_timer(&mut self) {
        if let Some(t) = self.expiry_timer.take() {
            t.abort();
        }
    }

    /// Arms the one-shot expiry timer at `expires_at_ms` for `generation`.
    fn arm_expiry_timer(&mut self, expires_at_ms: i64, generation: u64) {
        self.cancel_expiry_timer();
        let delay = (expires_at_ms - self.now()).max(0) as u64;
        let tx = self.h.tx.clone();
        self.expiry_timer = Some(tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            let _ = tx.send(Msg::ExpiryDue { generation });
        }));
    }

    /// Makes the session active and publishes the activation.
    fn activate(&mut self, row: SessionRow, access_token: Zeroizing<String>, api_key: String, origin: ActivationOrigin) {
        let generation = self.bump_generation();
        let auth = Arc::new(KiteAuth { api_key, access_token, generation });
        self.h.shared.auth.store(Some(auth));
        self.stored = None;
        let view = row.view(SessionState::Active, generation, None);
        self.arm_expiry_timer(row.expires_at_ms, generation);
        self.row = Some(row);
        self.set_view(view);
        self.deps().bus.publish_global(AppEvent::SessionActivated { generation, origin });
        tracing::info!(generation, origin = ?origin, "kite session active");
    }

    /// Ends an active (or unverified) session: clears `auth`, bumps the
    /// generation and publishes `SessionEnded`. The caller sets the next view.
    fn end_session(&mut self, reason: SessionEndReason) -> u64 {
        let had_session = self.h.shared.auth.load().is_some() || self.stored.is_some();
        self.h.shared.auth.store(None);
        self.cancel_expiry_timer();
        let generation = self.bump_generation();
        if had_session {
            self.deps().bus.publish_global(AppEvent::SessionEnded { generation, reason });
        }
        generation
    }

    fn reply_startup(&mut self, r: AppResult<SessionView>) {
        for w in self.startup_waiters.drain(..) {
            let _ = w.send(r.clone());
        }
    }

    // ------------------------------------------------------------------
    // Startup and reuse
    // ------------------------------------------------------------------

    async fn on_startup(&mut self, reply: ViewReply) {
        if self.verify_in_flight {
            self.startup_waiters.push(reply);
            return;
        }
        let settings = match self.deps().db.broker_settings().await {
            Ok(s) => s,
            Err(e) => {
                let _ = reply.send(Err(e));
                return;
            }
        };
        let row = match self.deps().db.read(read_session_row).await {
            Ok(r) => r,
            Err(e) => {
                let _ = reply.send(Err(e));
                return;
            }
        };
        if let Some(r) = &row {
            // Keep the generation increasing across restarts.
            let g = self.generation().max(r.generation);
            self.h.shared.generation.store(g, Ordering::SeqCst);
        }
        let Some(api_key) = settings.api_key else {
            let v = self.logged_out_view(None);
            self.set_view(v.clone());
            let _ = reply.send(Ok(v));
            return;
        };
        let Some(row) = row else {
            let v = self.logged_out_view(None);
            self.set_view(v.clone());
            let _ = reply.send(Ok(v));
            return;
        };
        let now = self.now();
        if now >= row.expires_at_ms {
            // Expired while the app was closed: no network call.
            self.clear_stored_session().await;
            let v = self.logged_out_view(Some("The saved Kite session expired at 06:00 IST. Log in again.".into()));
            self.set_view(v.clone());
            let _ = reply.send(Ok(v));
            return;
        }
        let key = api_key.clone();
        let token = match self.secrets_call(move |s| s.access_token(&key)).await {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %e, "could not read the saved access token");
                None
            }
        };
        let Some(token) = token else {
            self.clear_stored_session().await;
            let v = self.logged_out_view(None);
            self.set_view(v.clone());
            let _ = reply.send(Ok(v));
            return;
        };
        self.stored = Some(Arc::new(KiteAuth { api_key, access_token: token, generation: self.generation() }));
        self.row = Some(row);
        self.startup_waiters.push(reply);
        self.start_verify();
    }

    /// Spawns one `GET /user/profile` for the stored token.
    fn start_verify(&mut self) {
        let Some(auth) = self.stored.clone() else { return };
        self.verify_in_flight = true;
        let epoch = self.epoch;
        let kite = self.deps().kite.clone();
        let tx = self.h.tx.clone();
        tauri::async_runtime::spawn(async move {
            let result = kite.profile(&auth).await;
            let _ = tx.send(Msg::VerifyDone { epoch, result });
        });
    }

    async fn on_verify_done(&mut self, epoch: u64, result: Result<KiteProfile, KiteError>) {
        self.verify_in_flight = false;
        if epoch != self.epoch || self.stored.is_none() {
            let v = self.h.view();
            self.reply_startup(Ok(v));
            return;
        }
        let row = self.row.clone();
        match (result, row) {
            (Ok(profile), Some(mut row)) if profile.user_id == row.user_id => {
                row.apply_profile(&profile);
                let stored = self.stored.take().expect("checked above");
                let auth = Arc::try_unwrap(stored).unwrap_or_else(|a| (*a).clone());
                self.activate(row, auth.access_token, auth.api_key, ActivationOrigin::Reuse);
                let v = self.h.view();
                self.reply_startup(Ok(v));
            }
            (Ok(profile), _) => {
                tracing::warn!(user = %profile.user_id, "saved token belongs to another user, discarding it");
                self.clear_stored_session().await;
                self.bump_generation();
                let v = self.logged_out_view(Some(
                    "The saved Kite session belongs to a different account. Log in again.".into(),
                ));
                self.set_view(v.clone());
                self.reply_startup(Ok(v));
            }
            (Err(e), _) if e.is_session_dead() => {
                self.clear_stored_session().await;
                self.bump_generation();
                let v = self.logged_out_view(Some("The saved Kite session is no longer valid. Log in again.".into()));
                self.set_view(v.clone());
                self.reply_startup(Ok(v));
            }
            (Err(e), row) => {
                let message = format!(
                    "Kite could not be reached to confirm the saved session ({}). Log in again, or return to the app later to retry.",
                    e.message()
                );
                let v = match row {
                    Some(r) => r.view(SessionState::Unverified, self.generation(), Some(message)),
                    None => SessionView {
                        state: SessionState::Unverified,
                        generation: self.generation(),
                        message: Some(message),
                        ..Default::default()
                    },
                };
                self.set_view(v.clone());
                self.reply_startup(Ok(v));
            }
        }
    }

    async fn on_trigger(&mut self) {
        match self.state() {
            SessionState::Unverified if !self.verify_in_flight && self.stored.is_some() => {
                let expired = self.row.as_ref().is_some_and(|r| self.now() >= r.expires_at_ms);
                if expired {
                    self.clear_stored_session().await;
                    self.bump_generation();
                    let v = self.logged_out_view(Some(SESSION_EXPIRED_MESSAGE.into()));
                    self.set_view(v);
                } else {
                    self.start_verify();
                }
            }
            SessionState::Active => {
                if let Some(r) = &self.row {
                    if self.now() >= r.expires_at_ms {
                        let g = self.generation();
                        self.on_expiry(g).await;
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Interactive login
    // ------------------------------------------------------------------

    async fn on_start_login(&mut self) -> AppResult<Started> {
        match self.state() {
            SessionState::Exchanging => return Err(AppError::busy("A login is already being completed. Wait a moment.")),
            SessionState::Active => {
                return Err(AppError::validation("You are already logged in to Kite. Log out first to log in again."))
            }
            _ => {}
        }
        let settings = self.deps().db.broker_settings().await?;
        let Some(api_key) = settings.api_key.clone() else {
            return Err(AppError::validation("Save the API key in Settings before logging in."));
        };
        if !self.secrets_call(|s| s.has_api_secret()).await? {
            return Err(AppError::validation("Save the API secret in Settings before logging in."));
        }
        let now = self.now();
        let (pending, state) = PendingLogin::create(now);
        let url = auth::login_url(&api_key, &state)?;
        drop(state);

        if self.state() != SessionState::LoggingIn {
            self.resting = self.h.view();
        }
        self.epoch += 1;
        self.attempt += 1;
        self.pending = Some(pending);

        let attempt = self.attempt;
        let h1 = self.h.clone();
        let tx = self.h.tx.clone();
        login_window::open(
            &self.deps().app,
            url,
            settings.redirect_url.clone(),
            Box::new(move |u| h1.deliver_redirect(u)),
            Box::new(move || {
                let _ = tx.send(Msg::LoginWindowClosed { attempt });
            }),
        )?;
        let mut v = self.resting.clone();
        v.state = SessionState::LoggingIn;
        v.message = Some("Complete the login in the Kite window.".into());
        v.generation = self.generation();
        self.set_view(v);
        Ok(Started::YES)
    }

    fn on_window_closed(&mut self, attempt: u64) {
        if attempt != self.attempt || self.state() != SessionState::LoggingIn {
            return;
        }
        // The pending login stays valid for its TTL so a pasted redirect URL
        // still works; the view goes back to where it was.
        let mut v = self.resting.clone();
        v.generation = self.generation();
        self.set_view(v);
    }

    fn on_cancel_login(&mut self) -> AppResult<SessionView> {
        login_window::close(&self.deps().app);
        self.pending = None;
        let state = self.state();
        if matches!(state, SessionState::LoggingIn | SessionState::Exchanging) {
            // Discard an exchange in flight.
            self.epoch += 1;
            for w in self.exchange_waiters.drain(..) {
                let _ = w.send(Err(AppError::validation("The login was cancelled.")));
            }
            let mut v = self.resting.clone();
            v.generation = self.generation();
            self.set_view(v);
        }
        Ok(self.h.view())
    }

    async fn on_redirect(&mut self, url: String, reply: Option<ViewReply>) {
        let from_window = reply.is_none();
        let fail = |this: &mut Self, e: AppError, reply: Option<ViewReply>| {
            match reply {
                Some(r) => {
                    let _ = r.send(Err(e));
                }
                None => {
                    this.deps().bus.alert(None, Severity::Warning, "Kite login failed.", Some(e.message.clone()));
                    if this.state() == SessionState::LoggingIn {
                        let mut v = this.resting.clone();
                        v.generation = this.generation();
                        v.message = Some(e.message.clone());
                        this.set_view(v);
                    }
                }
            }
        };
        if self.state() == SessionState::Exchanging {
            return fail(self, AppError::busy("A login is already being completed. Wait a moment."), reply);
        }
        if self.state() == SessionState::Active {
            return fail(self, AppError::validation("You are already logged in to Kite."), reply);
        }
        let params = match auth::parse_redirect(&url) {
            Ok(p) => p,
            Err(e) => return fail(self, e, reply),
        };
        let now = self.now();
        let request_token = match auth::validate_redirect(&params, &mut self.pending, now) {
            Ok(t) => t,
            Err(e) => return fail(self, e, reply),
        };
        if !from_window {
            login_window::close(&self.deps().app);
        }
        let settings = match self.deps().db.broker_settings().await {
            Ok(s) => s,
            Err(e) => return fail(self, e, reply),
        };
        let Some(api_key) = settings.api_key else {
            return fail(self, AppError::validation("Save the API key in Settings before logging in."), reply);
        };
        if self.state() != SessionState::LoggingIn {
            self.resting = self.h.view();
        }
        self.epoch += 1;
        let epoch = self.epoch;
        if let Some(r) = reply {
            self.exchange_waiters.push(r);
        }
        let mut v = self.resting.clone();
        v.state = SessionState::Exchanging;
        v.message = Some("Completing the Kite login.".into());
        v.generation = self.generation();
        self.set_view(v);

        // Exchange in a task so a logout or credential change can overtake it.
        let kite = self.deps().kite.clone();
        let secrets = self.deps().secrets.clone();
        let tx = self.h.tx.clone();
        tauri::async_runtime::spawn(async move {
            let key = api_key.clone();
            let checksum = tokio::task::spawn_blocking(move || -> AppResult<Zeroizing<String>> {
                let secret = secrets.api_secret()?.ok_or_else(|| {
                    AppError::validation("The API secret is not saved. Save it in Settings and log in again.")
                })?;
                Ok(Zeroizing::new(auth::checksum(&key, &request_token, &secret)))
                // `secret` (Zeroizing) is wiped here.
            })
            .await;
            let result = match checksum {
                Ok(Ok(sum)) => {
                    // The request token is single use: never retried.
                    let token = params.request_token.clone().unwrap_or_default();
                    kite.create_session(&api_key, &token, &sum).await.map_err(ExchangeError::Kite)
                }
                Ok(Err(e)) => Err(ExchangeError::Local(e)),
                Err(e) => Err(ExchangeError::Local(e.into())),
            };
            let _ = tx.send(Msg::ExchangeDone { epoch, api_key, result });
        });
    }

    async fn on_exchange_done(&mut self, epoch: u64, api_key: String, result: Result<KiteSessionData, ExchangeError>) {
        if epoch != self.epoch || self.state() != SessionState::Exchanging {
            tracing::info!("discarding a token exchange result from a cancelled login");
            return;
        }
        let outcome = self.finish_exchange(api_key, result).await;
        let waiters: Vec<ViewReply> = self.exchange_waiters.drain(..).collect();
        match outcome {
            Ok(()) => {
                let v = self.h.view();
                let who = v.user_id.clone().unwrap_or_default();
                self.deps().bus.alert(None, Severity::Info, format!("Logged in to Kite as {who}."), None);
                for w in waiters {
                    let _ = w.send(Ok(v.clone()));
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "kite login failed");
                let mut v = self.resting.clone();
                v.generation = self.generation();
                v.message = Some(e.message.clone());
                self.set_view(v);
                self.deps().bus.alert(None, Severity::Warning, "Kite login failed.", Some(login_detail(&e)));
                for w in waiters {
                    let _ = w.send(Err(e.clone()));
                }
            }
        }
    }

    /// Validates the exchange reply and persists in order: credential store,
    /// session row, generation, `active`, `SessionActivated`.
    async fn finish_exchange(&mut self, api_key: String, result: Result<KiteSessionData, ExchangeError>) -> AppResult<()> {
        let data = match result {
            Ok(d) => d,
            Err(ExchangeError::Local(e)) => return Err(e),
            Err(ExchangeError::Kite(e)) => {
                return Err(match e {
                    // A 403 on the token exchange means the request token or checksum was refused.
                    KiteError::SessionDead { message } | KiteError::Rejected { message, .. } => AppError::new(
                        ErrorKind::Kite,
                        "Kite refused the login. Check the API secret in Settings and log in again.",
                    )
                    .with_detail(message),
                    other => other.into(),
                })
            }
        };
        if data.access_token.is_empty() {
            return Err(AppError::new(ErrorKind::Kite, "Kite did not return an access token. Log in again."));
        }
        if data.api_key != api_key {
            return Err(AppError::new(
                ErrorKind::Kite,
                "Kite returned a session for a different API key. Check the API key in Settings.",
            ));
        }
        // The settings may have changed while the exchange ran.
        let current = self.deps().db.broker_settings().await?.api_key;
        if current.as_deref() != Some(api_key.as_str()) {
            return Err(AppError::validation("The API key changed during the login. Log in again."));
        }

        let access_token = Zeroizing::new(data.access_token.clone());
        let now = self.now();
        let row = SessionRow {
            user_id: data.user_id.clone(),
            user_name: data.user_name.clone(),
            user_shortname: data.user_shortname.clone(),
            email: data.email.clone(),
            broker: data.broker.clone(),
            exchanges: data.exchanges.clone(),
            products: data.products.clone(),
            order_types: data.order_types.clone(),
            login_time: data.login_time.clone(),
            created_at_ms: now,
            expires_at_ms: session_expires_at(now),
            generation: self.generation() + 1,
        };
        drop(data);

        // 1. Credential store.
        let (k, t) = (api_key.clone(), access_token.clone());
        self.secrets_call(move |s| s.set_access_token(&k, &t)).await?;
        // 2. Session row; on failure remove the token again.
        let r2 = row.clone();
        if let Err(e) = self.deps().db.write(move |tx| write_session_row(tx, &r2)).await {
            let _ = self.secrets_call(|s| s.delete_access_token()).await;
            return Err(e);
        }
        // 3 and 4. Generation, active, SessionActivated.
        self.pending = None;
        self.activate(row, access_token, api_key, ActivationOrigin::Login);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Logout, expiry, rejection
    // ------------------------------------------------------------------

    async fn on_logout(&mut self) -> AppResult<SessionView> {
        login_window::close(&self.deps().app);
        self.pending = None;
        self.epoch += 1;
        for w in self.exchange_waiters.drain(..) {
            let _ = w.send(Err(AppError::validation("The login was cancelled by a logout.")));
        }
        let auth = self.h.shared.auth.load_full().or_else(|| self.stored.clone());
        // Stop the feed first (SessionEnded), then delete the stored token and
        // the session row before the network call: if the app is closed while
        // Kite is slow to answer, the next launch must not log back in.
        self.end_session(SessionEndReason::Logout);
        self.clear_stored_session().await;
        let mut message = None;
        if let Some(auth) = auth {
            match self.deps().kite.delete_session(&auth).await {
                Ok(()) => {}
                Err(e) if e.is_session_dead() => {}
                Err(e) => {
                    tracing::warn!(error = %e, "kite logout call failed");
                    let text =
                        "Kite could not be reached. You are logged out here, but the token stays valid at Kite until 06:00 IST.";
                    message = Some(text.to_string());
                    self.deps().bus.alert(None, Severity::Warning, text, Some(e.message().to_string()));
                }
            }
        }
        let v = self.logged_out_view(message);
        self.set_view(v.clone());
        Ok(v)
    }

    async fn on_expiry(&mut self, generation: u64) {
        if generation != self.generation() || self.state() != SessionState::Active {
            return;
        }
        tracing::info!("kite session reached its 06:00 IST expiry");
        self.end_session(SessionEndReason::Expired);
        self.clear_stored_session().await;
        let v = SessionView {
            state: SessionState::Expired,
            generation: self.generation(),
            message: Some(SESSION_EXPIRED_MESSAGE.into()),
            ..Default::default()
        };
        self.set_view(v);
        self.deps().bus.alert(None, Severity::Warning, SESSION_EXPIRED_MESSAGE, None);
    }

    fn on_token_rejected(&mut self, generation: u64, verdict: Option<oneshot::Sender<bool>>) {
        if generation != self.generation() || self.state() != SessionState::Active {
            return;
        }
        if let Some(v) = verdict {
            if self.feed_confirmed_valid == Some(generation) {
                // Already confirmed for this generation: no second profile call.
                let _ = v.send(true);
                return;
            }
            self.confirm_waiters.push(v);
        }
        if self.confirm_in_flight {
            return;
        }
        let Ok(auth) = self.h.auth() else {
            self.confirm_waiters.clear();
            return;
        };
        self.confirm_in_flight = true;
        let kite = self.deps().kite.clone();
        let tx = self.h.tx.clone();
        tauri::async_runtime::spawn(async move {
            let result = kite.profile(&auth).await;
            let _ = tx.send(Msg::ConfirmDone { generation, result });
        });
    }

    async fn on_confirm_done(&mut self, generation: u64, result: Result<KiteProfile, KiteError>) {
        self.confirm_in_flight = false;
        let waiters = std::mem::take(&mut self.confirm_waiters);
        if generation != self.generation() || self.state() != SessionState::Active {
            return;
        }
        let valid = result.is_ok();
        if valid && !waiters.is_empty() {
            self.feed_confirmed_valid = Some(generation);
        }
        for w in waiters {
            let _ = w.send(valid);
        }
        match result {
            Err(e) if e.is_session_dead() => {
                tracing::warn!("kite confirmed the access token is no longer valid");
                self.end_session(SessionEndReason::TokenRejected);
                self.clear_stored_session().await;
                let v = SessionView {
                    state: SessionState::Expired,
                    generation: self.generation(),
                    message: Some(SESSION_ENDED_MESSAGE.into()),
                    ..Default::default()
                };
                self.set_view(v);
                self.deps().bus.alert(
                    None,
                    Severity::Critical,
                    SESSION_ENDED_MESSAGE,
                    Some(
                        "Kite rejected the access token. A common cause is a login with the same API key elsewhere."
                            .into(),
                    ),
                );
            }
            Ok(_) => tracing::info!("profile check passed after a rejected call; the session stays active"),
            Err(e) => tracing::info!(error = %e, "profile check after a rejected call failed; the session stays active"),
        }
    }

    // ------------------------------------------------------------------
    // Broker configuration
    // ------------------------------------------------------------------

    async fn on_save_config(&mut self, args: SaveBrokerConfig) -> AppResult<BrokerConfigView> {
        let redirect = settings::validate_redirect_url(&args.redirect_url)?;
        let new_key = match args.api_key.as_deref().map(str::trim) {
            Some(k) if !k.is_empty() => Some(settings::validate_api_key(k)?),
            _ => None,
        };
        let new_secret = match args.api_secret.as_deref().map(str::trim) {
            Some(s) if !s.is_empty() => Some(Zeroizing::new(settings::validate_api_secret(s)?)),
            _ => None,
        };
        let current = self.deps().db.broker_settings().await?;
        let key_changes = new_key.as_ref().is_some_and(|k| current.api_key.as_deref() != Some(k.as_str()));
        let secret_changes = match &new_secret {
            Some(s) => {
                let s2 = s.clone();
                let old = self.secrets_call(|sec| sec.api_secret()).await?;
                old.as_deref().map(|o| o.as_str()) != Some(s2.as_str())
            }
            None => false,
        };
        let credentials_change = key_changes || secret_changes;
        let has_session = matches!(
            self.state(),
            SessionState::Active | SessionState::Unverified | SessionState::LoggingIn | SessionState::Exchanging
        );
        if credentials_change && has_session && args.confirm_end_session != Some(true) {
            return Err(AppError::validation(
                "Changing the API key or secret ends the current Kite session. Confirm to continue.",
            )
            .with_detail(CONFIRM_END_SESSION_DETAIL));
        }

        let now = self.now();
        if let Some(s) = new_secret.clone() {
            self.secrets_call(move |sec| sec.set_api_secret(&s)).await?;
        }
        let key_to_save = new_key.clone();
        self.deps()
            .db
            .write(move |tx| {
                if let Some(k) = key_to_save {
                    settings::set(tx, keys::KITE_API_KEY, &k, now)?;
                }
                settings::set(tx, keys::KITE_REDIRECT_URL, &redirect, now)
            })
            .await?;

        if credentials_change && has_session {
            login_window::close(&self.deps().app);
            self.pending = None;
            self.epoch += 1;
            for w in self.exchange_waiters.drain(..) {
                let _ = w.send(Err(AppError::validation("The login was cancelled because the credentials changed.")));
            }
            self.end_session(SessionEndReason::CredentialsChanged);
            self.clear_stored_session().await;
            let v = self.logged_out_view(Some("The API key or secret changed. Log in again.".into()));
            self.set_view(v);
        }
        self.h.broker_config().await
    }
}

/// Alert detail for a failed login: the error detail when present.
fn login_detail(e: &AppError) -> String {
    match &e.detail {
        Some(d) => format!("{} {d}", e.message),
        None => e.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ist_ms;

    #[test]
    fn expiry_instants() {
        // Login at 00:30 IST: same day 06:00.
        assert_eq!(session_expires_at(ist_ms(2026, 12, 11, 0, 30, 0)), ist_ms(2026, 12, 11, 6, 0, 0));
        // 05:59 IST: same day 06:00.
        assert_eq!(session_expires_at(ist_ms(2026, 12, 11, 5, 59, 0)), ist_ms(2026, 12, 11, 6, 0, 0));
        // Exactly 06:00 IST: next day 06:00 (strictly after).
        assert_eq!(session_expires_at(ist_ms(2026, 12, 11, 6, 0, 0)), ist_ms(2026, 12, 12, 6, 0, 0));
        // 23:00 IST: next day 06:00.
        assert_eq!(session_expires_at(ist_ms(2026, 12, 10, 23, 0, 0)), ist_ms(2026, 12, 11, 6, 0, 0));
        // Month and year boundaries.
        assert_eq!(session_expires_at(ist_ms(2026, 12, 31, 9, 15, 0)), ist_ms(2027, 1, 1, 6, 0, 0));
    }

    #[test]
    fn session_row_round_trip() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn, 0).unwrap();
        assert_eq!(read_session_row(&conn).unwrap(), None);
        let row = SessionRow {
            user_id: "AB1234".into(),
            user_name: Some("A B".into()),
            user_shortname: None,
            email: None,
            broker: Some("ZERODHA".into()),
            exchanges: vec!["NSE".into(), "MCX".into()],
            products: vec!["MIS".into()],
            order_types: vec!["LIMIT".into()],
            login_time: Some("2026-12-10 09:00:00".into()),
            created_at_ms: 1,
            expires_at_ms: 2,
            generation: 7,
        };
        write_session_row(&conn, &row).unwrap();
        write_session_row(&conn, &row).unwrap();
        assert_eq!(read_session_row(&conn).unwrap(), Some(row.clone()));
        let v = row.view(SessionState::Active, 8, None);
        assert_eq!(v.user_id.as_deref(), Some("AB1234"));
        assert_eq!(v.expires_at_ms, Some(2));
        delete_session_row(&conn).unwrap();
        assert_eq!(read_session_row(&conn).unwrap(), None);
    }
}
