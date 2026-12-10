//! Kite HTTP client (owner: AGENT KITE).
//!
//! Responsibilities:
//! - one `reqwest::Client` (rustls, gzip) shared by every REST call;
//! - the one place that builds `Authorization: token api_key:access_token`
//!   and `X-Kite-Version: 3` ([`authorization_header`]);
//! - rate limiters: quotes 1 per second, historical 3 per second, orders 10 per second;
//! - the response classifier used by every REST call (spec section 4 item 10).
//!
//! No call is ever retried automatically. Nothing here polls.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::Instant;
use url::Url;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult, ErrorKind};

use super::KiteAuth;

/// REST base URL.
pub const API_BASE: &str = "https://api.kite.trade";
/// Login page (`?v=3&api_key=..&redirect_params=..`).
pub const LOGIN_URL: &str = "https://kite.zerodha.com/connect/login";
/// WebSocket URL (`?api_key=..&access_token=..`). Never log the full URL.
pub const WS_URL: &str = "wss://ws.kite.trade";
/// Value of the `X-Kite-Version` header.
pub const KITE_VERSION: &str = "3";

/// Timeouts from the spec.
pub mod timeouts {
    use std::time::Duration;
    /// Default REST timeout (profile, books, quotes, logout).
    pub const DEFAULT: Duration = Duration::from_secs(10);
    /// `POST /session/token`.
    pub const SESSION_TOKEN: Duration = Duration::from_secs(15);
    /// Place, modify, cancel.
    pub const ORDER: Duration = Duration::from_secs(5);
    /// Instruments dump total.
    pub const INSTRUMENTS_TOTAL: Duration = Duration::from_secs(120);
    /// TCP and TLS connect.
    pub const CONNECT: Duration = Duration::from_secs(10);
}

/// Classified failure of a Kite call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KiteError {
    /// HTTP 403 or `error_type == TokenException`. The caller reports it to the
    /// SessionHandle, which confirms once with `/user/profile`.
    SessionDead { message: String },
    /// HTTP 429, or a local limiter refused.
    RateLimited { message: String },
    /// 5xx, timeout or transport error on a call that is safe to treat as failed
    /// (reads). The UI keeps the last good data.
    Transient { message: String },
    /// Other 4xx with a Kite envelope.
    Rejected { error_type: String, message: String },
    /// The request never left the app (connect error, DNS, TLS before send).
    NotSent { message: String },
    /// An order request was sent but its result is unknown (timeout after send,
    /// 5xx, unreadable body). Never resend; resolve by tag.
    Unknown { message: String },
}

impl KiteError {
    /// Placeholder used by skeleton code: nothing was sent.
    pub fn not_implemented(what: &str) -> Self {
        KiteError::NotSent { message: format!("Not implemented yet: {what}.") }
    }

    pub fn is_session_dead(&self) -> bool {
        matches!(self, KiteError::SessionDead { .. })
    }

    /// Kite's own text, when there is one.
    pub fn message(&self) -> &str {
        match self {
            KiteError::SessionDead { message }
            | KiteError::RateLimited { message }
            | KiteError::Transient { message }
            | KiteError::NotSent { message }
            | KiteError::Unknown { message }
            | KiteError::Rejected { message, .. } => message,
        }
    }
}

impl From<KiteError> for AppError {
    fn from(e: KiteError) -> Self {
        match e {
            KiteError::SessionDead { message } => {
                AppError::new(ErrorKind::SessionDead, "Your Kite session ended. Log in again.").with_detail(message)
            }
            KiteError::RateLimited { message } => {
                AppError::new(ErrorKind::RateLimited, "Kite is rate limiting requests. Wait a moment and try again.")
                    .with_detail(message)
            }
            KiteError::Transient { message } => {
                AppError::new(ErrorKind::Network, "Kite could not be reached. Check the connection and try again.")
                    .with_detail(message)
            }
            KiteError::Rejected { error_type, message } => {
                AppError::new(ErrorKind::Kite, "Kite rejected the request.").with_detail(format!("{error_type}: {message}"))
            }
            KiteError::NotSent { message } => {
                if message.starts_with("Not implemented yet") {
                    AppError::new(ErrorKind::Internal, message)
                } else {
                    AppError::new(ErrorKind::Network, "The request was not sent to Kite. Check the connection.")
                        .with_detail(message)
                }
            }
            KiteError::Unknown { message } => AppError::new(
                ErrorKind::Network,
                "Kite did not confirm the result. Check the orderbook before trying again.",
            )
            .with_detail(message),
        }
    }
}

/// Classifies an HTTP status and body into the `data` member or a [`KiteError`].
///
/// Rules (spec section 4 item 10): 403 or `TokenException` is `SessionDead`;
/// 429 is `RateLimited`; 5xx is `Transient` (or `Unknown` for order writes,
/// decided by the caller); other 4xx with an envelope is `Rejected`;
/// 2xx must carry `status: success`.
pub fn classify_response(status: u16, body: &[u8]) -> Result<serde_json::Value, KiteError> {
    let _ = (status, body);
    Err(KiteError::not_implemented("Kite response classifier"))
}

/// Builds the `Authorization` header value. The only place the access token is
/// combined into a header.
pub fn authorization_header(auth: &KiteAuth) -> Zeroizing<String> {
    Zeroizing::new(format!("token {}:{}", auth.api_key, auth.access_token.as_str()))
}

/// Minimum-interval limiter: `acquire` waits (one-shot sleep) until the next
/// slot. Not a poll: each caller sleeps at most once.
pub struct RateLimiter {
    min_interval: Duration,
    next_free: AsyncMutex<Instant>,
}

impl RateLimiter {
    /// `per_second` requests per second.
    pub fn per_second(per_second: u32) -> Self {
        let per_second = per_second.max(1);
        Self {
            min_interval: Duration::from_millis(1000 / per_second as u64),
            next_free: AsyncMutex::new(Instant::now()),
        }
    }

    /// Waits for the next slot.
    pub async fn acquire(&self) {
        let wait_until = {
            let mut next = self.next_free.lock().await;
            let now = Instant::now();
            let slot = if *next > now { *next } else { now };
            *next = slot + self.min_interval;
            slot
        };
        tokio::time::sleep_until(wait_until).await;
    }
}

/// One REST request description.
#[derive(Debug, Clone)]
pub struct KiteRequest<'a> {
    pub method: Method,
    /// Path below [`API_BASE`], for example `/orders/regular`.
    pub path: Cow<'a, str>,
    pub query: Vec<(&'static str, String)>,
    /// `application/x-www-form-urlencoded` body.
    pub form: Option<Vec<(&'static str, String)>>,
    /// JSON body (margins).
    pub json: Option<serde_json::Value>,
    pub timeout: Duration,
    /// True for order writes: a timeout after send or a 5xx becomes `Unknown`.
    pub is_order_write: bool,
}

impl<'a> KiteRequest<'a> {
    pub fn get(path: impl Into<Cow<'a, str>>) -> Self {
        Self {
            method: Method::GET,
            path: path.into(),
            query: Vec::new(),
            form: None,
            json: None,
            timeout: timeouts::DEFAULT,
            is_order_write: false,
        }
    }
}

struct ClientInner {
    http: reqwest::Client,
    api_base: Url,
    quote_limiter: RateLimiter,
    history_limiter: RateLimiter,
    order_limiter: RateLimiter,
}

/// Cloneable Kite REST client.
#[derive(Clone)]
pub struct KiteClient {
    inner: Arc<ClientInner>,
}

impl std::fmt::Debug for KiteClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiteClient").field("api_base", &self.inner.api_base.as_str()).finish()
    }
}

impl KiteClient {
    /// Client for the real Kite API.
    pub fn new() -> AppResult<Self> {
        let base = Url::parse(API_BASE).map_err(|e| AppError::internal("Bad Kite base URL.").with_detail(e.to_string()))?;
        Self::with_base_url(base)
    }

    /// Client for another base URL (tests against a local server).
    pub fn with_base_url(api_base: Url) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .connect_timeout(timeouts::CONNECT)
            .gzip(true)
            .user_agent(concat!("AlgoApp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| AppError::internal("Could not create the HTTP client.").with_detail(e.to_string()))?;
        Ok(Self {
            inner: Arc::new(ClientInner {
                http,
                api_base,
                quote_limiter: RateLimiter::per_second(1),
                history_limiter: RateLimiter::per_second(3),
                order_limiter: RateLimiter::per_second(10),
            }),
        })
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    pub fn api_base(&self) -> &Url {
        &self.inner.api_base
    }

    /// Shared limiter for `/quote` and `/quote/ltp` (1 per second).
    pub fn quote_limiter(&self) -> &RateLimiter {
        &self.inner.quote_limiter
    }

    /// Limiter for historical candles (3 per second).
    pub fn history_limiter(&self) -> &RateLimiter {
        &self.inner.history_limiter
    }

    /// Limiter for order writes (10 per second).
    pub fn order_limiter(&self) -> &RateLimiter {
        &self.inner.order_limiter
    }

    /// Sends a request and decodes the `data` member of a success envelope.
    /// Adds `X-Kite-Version: 3` and, when `auth` is given, the `Authorization`
    /// header. Classifies failures with [`classify_response`]. Never retries.
    /// Never logs the URL query or headers.
    pub async fn send<T: DeserializeOwned>(
        &self,
        req: KiteRequest<'_>,
        auth: Option<&KiteAuth>,
    ) -> Result<T, KiteError> {
        let _ = (req, auth);
        Err(KiteError::not_implemented("Kite REST request"))
    }

    /// Sends a request and returns the raw body bytes (instruments dump, which
    /// is CSV, possibly gzip). `on_progress` receives the byte count so far.
    pub async fn send_raw(
        &self,
        req: KiteRequest<'_>,
        auth: Option<&KiteAuth>,
        on_progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Vec<u8>, KiteError> {
        let _ = (req, auth, on_progress);
        Err(KiteError::not_implemented("Kite raw download"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_header_shape() {
        let auth = KiteAuth { api_key: "key".into(), access_token: Zeroizing::new("tok".into()), generation: 1 };
        assert_eq!(authorization_header(&auth).as_str(), "token key:tok");
    }

    #[tokio::test(start_paused = true)]
    async fn limiter_spaces_calls() {
        let l = RateLimiter::per_second(2);
        let t0 = Instant::now();
        l.acquire().await;
        l.acquire().await;
        l.acquire().await;
        assert!(Instant::now() - t0 >= Duration::from_millis(1000));
    }

    #[test]
    fn errors_map_to_app_kinds() {
        let e: AppError = KiteError::SessionDead { message: "x".into() }.into();
        assert_eq!(e.kind, ErrorKind::SessionDead);
        let e: AppError = KiteError::not_implemented("y").into();
        assert!(e.is_not_implemented());
    }
}
