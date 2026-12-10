//! Kite login helpers (owner: AGENT KITE). Spec section 4, steps 1 to 5.
//!
//! - A random 32-byte `state` (hex) is sent through `redirect_params`; only its
//!   SHA-256 digest is kept in memory as [`PendingLogin`] (10 minute TTL, single
//!   use, at most one).
//! - The redirect is validated in this order: `state` matches an unconsumed,
//!   unexpired pending login; `status == success`; `request_token` non-empty and
//!   alphanumeric. The pending login is marked consumed before the exchange.
//! - `checksum = sha256_hex(api_key + request_token + api_secret)`.

use sha2::{Digest, Sha256};
use url::Url;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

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
        let _ = now_ms;
        todo!("AGENT KITE: random 32-byte state, keep sha256 digest only")
    }

    /// True when `state` matches, is unexpired at `now_ms` and unconsumed.
    pub fn matches(&self, state: &str, now_ms: i64) -> bool {
        let _ = (state, now_ms);
        todo!("AGENT KITE: constant-time digest comparison plus TTL and consumed checks")
    }
}

/// Login page URL:
/// `https://kite.zerodha.com/connect/login?v=3&api_key=KEY&redirect_params=state%3D<state>`.
pub fn login_url(api_key: &str, state: &str) -> AppResult<Url> {
    let _ = (api_key, state);
    Err(AppError::not_implemented("Kite login URL"))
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

/// True when `url` starts with the configured redirect URL (used by the login
/// window's navigation handler).
pub fn is_redirect(url: &str, redirect_url: &str) -> bool {
    let _ = (url, redirect_url);
    todo!("AGENT KITE: prefix match against the configured redirect URL")
}

/// Parses the redirect URL (from the login window or pasted by the user).
pub fn parse_redirect(url: &str) -> AppResult<RedirectParams> {
    let _ = url;
    Err(AppError::not_implemented("redirect URL parsing"))
}

/// Validates redirect parameters against the pending login in the documented
/// order, marks it consumed, and returns the request token.
pub fn validate_redirect(
    params: &RedirectParams,
    pending: &mut Option<PendingLogin>,
    now_ms: i64,
) -> AppResult<Zeroizing<String>> {
    let _ = (params, pending, now_ms);
    Err(AppError::not_implemented("redirect validation"))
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
}
