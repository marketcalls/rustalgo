//! Kite login helpers (owner: AGENT KITE). Spec section 4, steps 1 to 5.
//!
//! - A random 32-byte `state` (hex) is sent through `redirect_params`; only its
//!   SHA-256 digest is kept in memory as [`PendingLogin`] (10 minute TTL, single
//!   use, at most one).
//! - The redirect is validated in this order: `state` matches an unconsumed,
//!   unexpired pending login; `status == success`; `request_token` non-empty and
//!   alphanumeric. The pending login is marked consumed before the exchange.
//! - `checksum = sha256_hex(api_key + request_token + api_secret)`.

use rand::RngCore;
use sha2::{Digest, Sha256};
use url::Url;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

use super::client::LOGIN_URL;

/// Lifetime of a pending login.
pub const PENDING_LOGIN_TTL_MS: i64 = 10 * 60 * 1000;

/// `sha256_hex(api_key + request_token + api_secret)` (kite user.md).
pub fn checksum(api_key: &str, request_token: &str, api_secret: &str) -> String {
    let mut h = Sha256::new();
    h.update(api_key.as_bytes());
    h.update(request_token.as_bytes());
    h.update(api_secret.as_bytes());
    hex::encode(h.finalize())
}

fn digest_of(state: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(state.as_bytes());
    h.finalize().into()
}

/// Constant-time equality for two digests.
fn digest_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The one outstanding login attempt. Holds only the digest of `state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLogin {
    pub digest: [u8; 32],
    pub created_at_ms: i64,
    pub consumed: bool,
}

impl PendingLogin {
    /// Creates a pending login and returns it with the `state` value (hex) to
    /// put in the login URL. The caller must not keep the returned state.
    pub fn create(now_ms: i64) -> (PendingLogin, Zeroizing<String>) {
        let mut bytes = Zeroizing::new([0u8; 32]);
        rand::rng().fill_bytes(&mut bytes[..]);
        let state = Zeroizing::new(hex::encode(&bytes[..]));
        let pending = PendingLogin { digest: digest_of(&state), created_at_ms: now_ms, consumed: false };
        (pending, state)
    }

    /// True when the pending login has expired at `now_ms`.
    pub fn is_expired(&self, now_ms: i64) -> bool {
        now_ms - self.created_at_ms > PENDING_LOGIN_TTL_MS || now_ms < self.created_at_ms
    }

    /// True when `state` matches, is unexpired at `now_ms` and unconsumed.
    pub fn matches(&self, state: &str, now_ms: i64) -> bool {
        !self.consumed && !self.is_expired(now_ms) && digest_eq(&self.digest, &digest_of(state))
    }
}

/// Login page URL:
/// `https://kite.zerodha.com/connect/login?v=3&api_key=KEY&redirect_params=state%3D<state>`.
pub fn login_url(api_key: &str, state: &str) -> AppResult<Url> {
    if api_key.is_empty() {
        return Err(AppError::validation("Save the API key in Settings before logging in."));
    }
    let redirect_params = format!("state={state}");
    Url::parse_with_params(LOGIN_URL, [("v", "3"), ("api_key", api_key), ("redirect_params", redirect_params.as_str())])
        .map_err(|e| AppError::internal("Could not build the Kite login URL.").with_detail(e.to_string()))
}

/// Query parameters Kite appends to the redirect URL.
#[derive(Clone, PartialEq, Eq)]
pub struct RedirectParams {
    pub status: Option<String>,
    pub request_token: Option<Zeroizing<String>>,
    pub state: Option<String>,
    pub action: Option<String>,
}

impl std::fmt::Debug for RedirectParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedirectParams")
            .field("status", &self.status)
            .field("request_token", &self.request_token.as_ref().map(|_| "<redacted>"))
            .field("state", &self.state.as_ref().map(|_| "<redacted>"))
            .field("action", &self.action)
            .finish()
    }
}

/// Path without a trailing slash (`/` stays `/`).
fn norm_path(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        "/"
    } else {
        t
    }
}

/// True when `url` starts with the configured redirect URL (used by the login
/// window's navigation handler). Compared on parsed parts: scheme, host (case
/// insensitive), port and path (the redirect path, with or without a trailing
/// slash, or a sub path of it). The query is ignored. There is no raw string
/// prefix test: `/callbackx` or `/callback.evil` never match `/callback`.
pub fn is_redirect(url: &str, redirect_url: &str) -> bool {
    if redirect_url.trim().is_empty() {
        return false;
    }
    let (Ok(u), Ok(r)) = (Url::parse(url), Url::parse(redirect_url.trim())) else { return false };
    if u.scheme() != r.scheme() || u.port_or_known_default() != r.port_or_known_default() {
        return false;
    }
    let same_host = match (u.host_str(), r.host_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    };
    if !same_host {
        return false;
    }
    let up = norm_path(u.path());
    let rp = norm_path(r.path());
    rp == "/" || up == rp || up.starts_with(&format!("{rp}/"))
}

/// Parses the redirect URL (from the login window or pasted by the user).
pub fn parse_redirect(url: &str) -> AppResult<RedirectParams> {
    let parsed = Url::parse(url.trim()).map_err(|_| {
        AppError::validation("The pasted text is not a URL. Copy the full address of the page Kite redirected to.")
    })?;
    let mut params = RedirectParams { status: None, request_token: None, state: None, action: None };
    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "status" => params.status = Some(v.into_owned()),
            "request_token" => params.request_token = Some(Zeroizing::new(v.into_owned())),
            "state" => params.state = Some(v.into_owned()),
            "action" => params.action = Some(v.into_owned()),
            _ => {}
        }
    }
    Ok(params)
}

/// Validates redirect parameters against the pending login in the documented
/// order, marks it consumed, and returns the request token.
pub fn validate_redirect(
    params: &RedirectParams,
    pending: &mut Option<PendingLogin>,
    now_ms: i64,
) -> AppResult<Zeroizing<String>> {
    // 1. state known, unused, unexpired.
    let Some(p) = pending.as_mut() else {
        return Err(AppError::validation(
            "There is no login in progress. Press Login with Kite and complete the login in the window that opens.",
        ));
    };
    let Some(state) = params.state.as_deref() else {
        return Err(AppError::validation(
            "This redirect URL does not come from a login started by this app. Press Login with Kite again.",
        ));
    };
    if p.consumed {
        return Err(AppError::validation(
            "This login was already used. Press Login with Kite again to start a new login.",
        ));
    }
    if p.is_expired(now_ms) {
        return Err(AppError::validation(
            "The login took longer than 10 minutes and expired. Press Login with Kite again.",
        ));
    }
    if !p.matches(state, now_ms) {
        return Err(AppError::validation(
            "This redirect URL belongs to a different login attempt. Press Login with Kite again.",
        ));
    }
    // 2. status == success.
    if params.status.as_deref() != Some("success") {
        let got = params.status.as_deref().unwrap_or("missing");
        return Err(AppError::validation("Kite did not report a successful login. Try logging in again.")
            .with_detail(format!("status: {got}")));
    }
    // 3. request_token non-empty and alphanumeric.
    let token = match params.request_token.as_ref() {
        Some(t) if !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()) => t.clone(),
        _ => {
            return Err(AppError::validation(
                "The redirect URL has no valid request token. Try logging in again.",
            ))
        }
    };
    // Consume before the exchange.
    p.consumed = true;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_vector() {
        // sha256("abc123" + "reqtok456" + "secret789")
        assert_eq!(
            checksum("abc123", "reqtok456", "secret789"),
            "10971a59d707242caa314d78d14cbf5da0765f5049189cd52c8a795db1e137d9"
        );
    }

    #[test]
    fn pending_login_state_and_ttl() {
        let (p, state) = PendingLogin::create(1_000);
        assert_eq!(state.len(), 64);
        assert!(state.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(p.matches(&state, 1_000));
        assert!(p.matches(&state, 1_000 + PENDING_LOGIN_TTL_MS));
        assert!(!p.matches(&state, 1_000 + PENDING_LOGIN_TTL_MS + 1));
        assert!(!p.matches("00", 1_000));
        let (p2, state2) = PendingLogin::create(1_000);
        assert_ne!(state.as_str(), state2.as_str());
        assert!(!p2.matches(&state, 1_000));
    }

    #[test]
    fn login_url_shape() {
        let u = login_url("kitekey", "ab12").unwrap();
        assert_eq!(
            u.as_str(),
            "https://kite.zerodha.com/connect/login?v=3&api_key=kitekey&redirect_params=state%3Dab12"
        );
    }

    #[test]
    fn redirect_prefix_matching() {
        let r = "http://127.0.0.1:5000/zerodha/callback";
        assert!(is_redirect("http://127.0.0.1:5000/zerodha/callback?status=success&request_token=x", r));
        assert!(is_redirect("http://127.0.0.1:5000/zerodha/callback/?status=success", r));
        assert!(!is_redirect("https://kite.zerodha.com/connect/login?v=3", r));
        assert!(!is_redirect("http://127.0.0.1:5001/zerodha/callback", r));
        assert!(!is_redirect("http://127.0.0.1:5000/zerodha/other", r));
        assert!(!is_redirect("http://127.0.0.1:5000/zerodha/callbackx", "http://127.0.0.1:5000/zerodha/callback/"));
        // No raw prefix match on the unparsed text.
        assert!(!is_redirect("http://127.0.0.1:5000/zerodha/callbackx", r));
        assert!(!is_redirect("http://127.0.0.1:5000/zerodha/callback.evil", r));
    }

    fn redirect(state: &str, status: &str, token: &str) -> RedirectParams {
        parse_redirect(&format!(
            "http://127.0.0.1:5000/zerodha/callback?action=login&type=login&status={status}&request_token={token}&state={state}"
        ))
        .unwrap()
    }

    #[test]
    fn redirect_validation_order_and_single_use() {
        let (p, state) = PendingLogin::create(0);
        let mut pending = Some(p);
        // Wrong state first.
        assert!(validate_redirect(&redirect("beef", "success", "abc"), &mut pending, 10).is_err());
        // Right state, failed status.
        assert!(validate_redirect(&redirect(&state, "cancelled", "abc"), &mut pending, 10).is_err());
        // Bad token.
        assert!(validate_redirect(&redirect(&state, "success", "ab-c"), &mut pending, 10).is_err());
        assert!(!pending.as_ref().unwrap().consumed);
        // Good.
        let tok = validate_redirect(&redirect(&state, "success", "Req123"), &mut pending, 10).unwrap();
        assert_eq!(tok.as_str(), "Req123");
        assert!(pending.as_ref().unwrap().consumed);
        // Second use refused.
        assert!(validate_redirect(&redirect(&state, "success", "Req123"), &mut pending, 11).is_err());
        // Expired.
        let (p, state) = PendingLogin::create(0);
        let mut pending = Some(p);
        let e = validate_redirect(&redirect(&state, "success", "Req1"), &mut pending, PENDING_LOGIN_TTL_MS + 5)
            .unwrap_err();
        assert!(e.message.contains("expired"));
        // No pending login at all.
        let mut none = None;
        assert!(validate_redirect(&redirect(&state, "success", "Req1"), &mut none, 0).is_err());
        // Debug never shows the token.
        assert!(!format!("{:?}", redirect(&state, "success", "Req123")).contains("Req123"));
    }

    #[test]
    fn pasted_garbage_is_refused() {
        assert!(parse_redirect("not a url").is_err());
        assert!(parse_redirect("  http://127.0.0.1:5000/zerodha/callback?status=success  ").is_ok());
    }
}
