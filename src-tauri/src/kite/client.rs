//! Kite HTTP client (owner: AGENT KITE).
//!
//! Responsibilities:
//! - one `reqwest::Client` (rustls, gzip) shared by every REST call;
//! - the one place that builds `Authorization: token api_key:access_token`
//!   and `X-Kite-Version: 3` ([`authorization_header`]);
//! - rate limiters: quotes 1 per second, historical 3 per second, orders 10 per second;
//! - the response classifier used by every REST call (spec section 4 item 10).
//!
//! No call is ever retried automatically. Nothing here polls. URLs are never
//! logged with their query string (logout and the WebSocket carry the token
//! there); only the method, the path and the HTTP status are logged.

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

    /// Kite `error_type` for rejections, a fixed word otherwise.
    pub fn error_type(&self) -> &str {
        match self {
            KiteError::SessionDead { .. } => "TokenException",
            KiteError::RateLimited { .. } => "RateLimited",
            KiteError::Transient { .. } => "Transient",
            KiteError::Rejected { error_type, .. } => error_type,
            KiteError::NotSent { .. } => "NotSent",
            KiteError::Unknown { .. } => "Unknown",
        }
    }

    /// For order writes: a failure after the request may have reached Kite
    /// (5xx, read timeout, unreadable body) becomes `Unknown`.
    fn for_order_write(self) -> Self {
        match self {
            KiteError::Transient { message } => KiteError::Unknown { message },
            other => other,
        }
    }
}

impl std::fmt::Display for KiteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.error_type(), self.message())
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

/// Kite error envelope `{ status, message, error_type, data? }`.
#[derive(Debug, serde::Deserialize)]
struct Envelope {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error_type: Option<String>,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

/// Shortens a body for an error message (never contains secrets: Kite error
/// bodies carry no tokens).
fn body_excerpt(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    let mut out: String = text.chars().take(200).collect();
    if text.chars().count() > 200 {
        out.push_str("...");
    }
    out
}

/// Classifies an HTTP status and body into the `data` member or a [`KiteError`].
///
/// Rules (spec section 4 item 10): `TokenException`, or a 403 without a
/// readable `error_type`, is `SessionDead`. A 403 with another `error_type`
/// (for example `PermissionException` for historical data without the add-on)
/// is `Rejected`, so the UI shows Kite's text and no session check runs.
/// 429 is `RateLimited`; 5xx is `Transient` (or `Unknown` for order writes,
/// decided by the caller); other 4xx with an envelope is `Rejected`;
/// 2xx must carry `status: success`.
pub fn classify_response(status: u16, body: &[u8]) -> Result<serde_json::Value, KiteError> {
    let envelope: Option<Envelope> = serde_json::from_slice(body).ok();
    let error_type = envelope.as_ref().and_then(|e| e.error_type.clone()).unwrap_or_default();
    let kite_message = envelope.as_ref().and_then(|e| e.message.clone()).filter(|m| !m.trim().is_empty());

    if error_type == "TokenException" || (status == 403 && error_type.is_empty()) {
        return Err(KiteError::SessionDead {
            message: kite_message.unwrap_or_else(|| format!("HTTP {status}: the session is no longer valid.")),
        });
    }
    if status == 429 {
        return Err(KiteError::RateLimited {
            message: kite_message.unwrap_or_else(|| "HTTP 429: too many requests.".to_string()),
        });
    }
    if status >= 500 {
        let what = if error_type.is_empty() { format!("HTTP {status}") } else { format!("HTTP {status} {error_type}") };
        return Err(KiteError::Transient {
            message: match kite_message {
                Some(m) => format!("{what}: {m}"),
                None => format!("{what}: {}", body_excerpt(body)),
            },
        });
    }
    if status >= 400 {
        return Err(match envelope {
            Some(_) => KiteError::Rejected {
                error_type: if error_type.is_empty() { format!("HTTP {status}") } else { error_type },
                message: kite_message.unwrap_or_else(|| format!("HTTP {status}")),
            },
            None => KiteError::Rejected {
                error_type: format!("HTTP {status}"),
                message: format!("Kite answered HTTP {status}: {}", body_excerpt(body)),
            },
        });
    }
    if !(200..300).contains(&status) {
        return Err(KiteError::Transient { message: format!("Unexpected HTTP {status} from Kite.") });
    }
    let Some(env) = envelope else {
        return Err(KiteError::Transient { message: "Kite sent a response that is not valid JSON.".into() });
    };
    match env.status.as_deref() {
        Some("success") => Ok(env.data.unwrap_or(serde_json::Value::Null)),
        Some("error") => Err(KiteError::Rejected {
            error_type: if error_type.is_empty() { "GeneralException".into() } else { error_type },
            message: kite_message.unwrap_or_else(|| "Kite reported an error.".into()),
        }),
        _ => Err(KiteError::Transient { message: "Kite sent a response without a success status.".into() }),
    }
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
            // Ceiling division: 3 per second spaces calls 333,334 us apart, so
            // four calls can never start inside one second.
            min_interval: Duration::from_micros(1_000_000u64.div_ceil(u64::from(per_second))),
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
    fn new(method: Method, path: impl Into<Cow<'a, str>>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            form: None,
            json: None,
            timeout: timeouts::DEFAULT,
            is_order_write: false,
        }
    }

    pub fn get(path: impl Into<Cow<'a, str>>) -> Self {
        Self::new(Method::GET, path)
    }

    pub fn post(path: impl Into<Cow<'a, str>>) -> Self {
        Self::new(Method::POST, path)
    }

    pub fn put(path: impl Into<Cow<'a, str>>) -> Self {
        Self::new(Method::PUT, path)
    }

    pub fn delete(path: impl Into<Cow<'a, str>>) -> Self {
        Self::new(Method::DELETE, path)
    }

    pub fn query(mut self, key: &'static str, value: impl Into<String>) -> Self {
        self.query.push((key, value.into()));
        self
    }

    pub fn form(mut self, form: Vec<(&'static str, String)>) -> Self {
        self.form = Some(form);
        self
    }

    pub fn json(mut self, body: serde_json::Value) -> Self {
        self.json = Some(body);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Marks the request as an order write (place, modify, cancel) with the
    /// 5 s order timeout.
    pub fn order_write(mut self) -> Self {
        self.is_order_write = true;
        self.timeout = timeouts::ORDER;
        self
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

/// Classifies a transport error from reqwest. Order writes distinguish "never
/// sent" (connect failure) from "sent, result unknown" (anything later).
fn classify_transport(e: &reqwest::Error, is_order_write: bool) -> KiteError {
    // Strip the URL: it may carry a token in the query (logout).
    let text = e.without_url_ref_text();
    if e.is_connect() {
        return if is_order_write {
            KiteError::NotSent { message: format!("Could not connect to Kite: {text}") }
        } else {
            KiteError::Transient { message: format!("Could not connect to Kite: {text}") }
        };
    }
    if e.is_builder() {
        return KiteError::NotSent { message: format!("The request could not be built: {text}") };
    }
    let message = if e.is_timeout() {
        "Kite did not answer in time.".to_string()
    } else {
        format!("The connection to Kite failed: {text}")
    };
    if is_order_write {
        KiteError::Unknown { message }
    } else {
        KiteError::Transient { message }
    }
}

/// Small extension: the error text without the URL.
trait WithoutUrlText {
    fn without_url_ref_text(&self) -> String;
}

impl WithoutUrlText for reqwest::Error {
    fn without_url_ref_text(&self) -> String {
        let mut e = std::error::Error::source(self);
        // Walk to the innermost cause; it is the most informative and never
        // includes the request URL.
        let mut last: Option<String> = None;
        while let Some(cause) = e {
            last = Some(cause.to_string());
            e = cause.source();
        }
        last.unwrap_or_else(|| {
            if self.is_timeout() {
                "timed out".to_string()
            } else {
                "transport error".to_string()
            }
        })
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
            .user_agent(concat!("RustAlgo/", env!("CARGO_PKG_VERSION")))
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

    /// Full URL for a request: base plus path plus encoded query.
    fn url_for(&self, req: &KiteRequest<'_>) -> Result<Url, KiteError> {
        let mut url = self.inner.api_base.clone();
        let base_path = url.path().trim_end_matches('/').to_string();
        url.set_path(&format!("{base_path}{}", req.path));
        if !req.query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in &req.query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    /// Builds the reqwest request with the version and auth headers.
    fn build(&self, req: &KiteRequest<'_>, auth: Option<&KiteAuth>) -> Result<reqwest::RequestBuilder, KiteError> {
        let url = self.url_for(req)?;
        let mut rb = self
            .inner
            .http
            .request(req.method.clone(), url)
            .header("X-Kite-Version", KITE_VERSION)
            .timeout(req.timeout);
        if let Some(auth) = auth {
            let value = authorization_header(auth);
            let mut hv = reqwest::header::HeaderValue::from_str(value.as_str())
                .map_err(|_| KiteError::NotSent { message: "The access token contains invalid characters.".into() })?;
            hv.set_sensitive(true);
            rb = rb.header(reqwest::header::AUTHORIZATION, hv);
        }
        if let Some(form) = &req.form {
            rb = rb.form(form);
        }
        if let Some(json) = &req.json {
            rb = rb.json(json);
        }
        Ok(rb)
    }

    /// Sends a request and returns the HTTP status and the raw body.
    async fn execute(
        &self,
        req: &KiteRequest<'_>,
        auth: Option<&KiteAuth>,
        on_progress: Option<&(dyn Fn(u64) + Send + Sync)>,
    ) -> Result<(u16, Vec<u8>), KiteError> {
        let rb = self.build(req, auth)?;
        let started = std::time::Instant::now();
        let mut resp = rb.send().await.map_err(|e| classify_transport(&e, req.is_order_write))?;
        let status = resp.status().as_u16();
        let mut body: Vec<u8> = Vec::new();
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    body.extend_from_slice(&chunk);
                    if let Some(cb) = on_progress {
                        cb(body.len() as u64);
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let err = classify_transport(&e, req.is_order_write);
                    // The request reached Kite: a broken body is never "not sent".
                    return Err(match err {
                        KiteError::NotSent { message } if req.is_order_write => KiteError::Unknown { message },
                        KiteError::NotSent { message } => KiteError::Transient { message },
                        other => other,
                    });
                }
            }
        }
        tracing::debug!(
            method = %req.method,
            path = %req.path,
            status,
            bytes = body.len(),
            ms = started.elapsed().as_millis() as u64,
            "kite request"
        );
        Ok((status, body))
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
        let (status, body) = self.execute(&req, auth, None).await?;
        let result = classify_response(status, &body).and_then(|data| {
            serde_json::from_value::<T>(data).map_err(|e| KiteError::Transient {
                message: format!("Kite sent data in an unexpected shape: {e}"),
            })
        });
        match result {
            Ok(v) => Ok(v),
            Err(e) => {
                tracing::info!(method = %req.method, path = %req.path, status, error_type = e.error_type(), "kite request failed");
                Err(if req.is_order_write { e.for_order_write() } else { e })
            }
        }
    }

    /// Sends a request and returns the raw body bytes (instruments dump, which
    /// is CSV, possibly gzip). `on_progress` receives the byte count so far.
    /// A non-2xx answer is classified like any other call.
    pub async fn send_raw(
        &self,
        req: KiteRequest<'_>,
        auth: Option<&KiteAuth>,
        on_progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Vec<u8>, KiteError> {
        let (status, body) = self.execute(&req, auth, Some(on_progress)).await?;
        if (200..300).contains(&status) {
            return Ok(body);
        }
        match classify_response(status, &body) {
            Err(e) => Err(e),
            Ok(_) => Err(KiteError::Transient { message: format!("Unexpected HTTP {status} from Kite.") }),
        }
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

    #[tokio::test(start_paused = true)]
    async fn limiter_three_per_second_never_fits_four_in_one_second() {
        let l = RateLimiter::per_second(3);
        let t0 = Instant::now();
        for _ in 0..4 {
            l.acquire().await;
        }
        // The fourth call starts strictly after one second from the first.
        assert!(Instant::now() - t0 > Duration::from_millis(1000));
    }

    #[test]
    fn errors_map_to_app_kinds() {
        let e: AppError = KiteError::SessionDead { message: "x".into() }.into();
        assert_eq!(e.kind, ErrorKind::SessionDead);
        let e: AppError = KiteError::not_implemented("y").into();
        assert!(e.is_not_implemented());
    }

    #[test]
    fn classifier_success_returns_data() {
        let v = classify_response(200, br#"{"status":"success","data":{"order_id":"1"}}"#).unwrap();
        assert_eq!(v["order_id"], "1");
        let v = classify_response(200, br#"{"status":"success","data":true}"#).unwrap();
        assert_eq!(v, serde_json::Value::Bool(true));
    }

    #[test]
    fn classifier_403_and_token_exception_are_session_dead() {
        let e = classify_response(
            403,
            br#"{"status":"error","message":"Incorrect `api_key` or `access_token`.","error_type":"TokenException"}"#,
        )
        .unwrap_err();
        assert!(e.is_session_dead());
        assert!(e.message().contains("access_token"));
        // 403 without a body.
        assert!(classify_response(403, b"").unwrap_err().is_session_dead());
        // TokenException with an unusual status.
        let e = classify_response(400, br#"{"status":"error","message":"x","error_type":"TokenException"}"#).unwrap_err();
        assert!(e.is_session_dead());
    }

    #[test]
    fn classifier_403_permission_is_rejected_not_session_dead() {
        let e = classify_response(
            403,
            br#"{"status":"error","message":"Insufficient permission for that call.","error_type":"PermissionException"}"#,
        )
        .unwrap_err();
        assert_eq!(
            e,
            KiteError::Rejected {
                error_type: "PermissionException".into(),
                message: "Insufficient permission for that call.".into()
            }
        );
        // A 403 envelope without an error_type still means the session is gone.
        assert!(classify_response(403, br#"{"status":"error","message":"x"}"#).unwrap_err().is_session_dead());
    }

    #[test]
    fn classifier_429_is_rate_limited() {
        let e = classify_response(429, br#"{"status":"error","message":"Too many requests","error_type":"NetworkException"}"#)
            .unwrap_err();
        assert!(matches!(e, KiteError::RateLimited { .. }));
        assert!(matches!(classify_response(429, b"<html>").unwrap_err(), KiteError::RateLimited { .. }));
    }

    #[test]
    fn classifier_5xx_is_transient() {
        let e = classify_response(502, br#"{"status":"error","message":"OMS down","error_type":"NetworkException"}"#)
            .unwrap_err();
        assert!(matches!(&e, KiteError::Transient { message } if message.contains("NetworkException")));
        assert!(matches!(classify_response(503, b"<html>bad gateway</html>").unwrap_err(), KiteError::Transient { .. }));
        // Order writes turn it into Unknown.
        assert!(matches!(e.for_order_write(), KiteError::Unknown { .. }));
    }

    #[test]
    fn classifier_other_4xx_is_rejected() {
        let e = classify_response(
            400,
            br#"{"status":"error","message":"Insufficient funds. Required margin is 95417.84","error_type":"MarginException"}"#,
        )
        .unwrap_err();
        assert_eq!(
            e,
            KiteError::Rejected {
                error_type: "MarginException".into(),
                message: "Insufficient funds. Required margin is 95417.84".into()
            }
        );
        let e = classify_response(404, b"not found").unwrap_err();
        assert!(matches!(e, KiteError::Rejected { ref error_type, .. } if error_type == "HTTP 404"));
        // Rejections are definite: an order write keeps them.
        assert!(matches!(e.for_order_write(), KiteError::Rejected { .. }));
    }

    #[test]
    fn classifier_bad_2xx_bodies() {
        assert!(matches!(classify_response(200, b"not json").unwrap_err(), KiteError::Transient { .. }));
        assert!(matches!(classify_response(200, br#"{"data":1}"#).unwrap_err(), KiteError::Transient { .. }));
        let e = classify_response(200, br#"{"status":"error","message":"m","error_type":"InputException"}"#).unwrap_err();
        assert!(matches!(e, KiteError::Rejected { ref error_type, .. } if error_type == "InputException"));
    }

    #[test]
    fn url_keeps_base_path_and_encodes_query() {
        let c = KiteClient::with_base_url(Url::parse("http://127.0.0.1:9/prefix").unwrap()).unwrap();
        let req = KiteRequest::get("/quote").query("i", "NSE:NIFTY 50").query("i", "NSE:M&M");
        let url = c.url_for(&req).unwrap();
        assert_eq!(url.path(), "/prefix/quote");
        assert_eq!(url.query(), Some("i=NSE%3ANIFTY+50&i=NSE%3AM%26M"));
        let c = KiteClient::new().unwrap();
        let url = c.url_for(&KiteRequest::get("/user/profile")).unwrap();
        assert_eq!(url.as_str(), "https://api.kite.trade/user/profile");
    }
}
