//! Application error type shared by every module and returned by every command.
//!
//! On the IPC wire an error is `{ kind, message, detail? }` (spec section 12).
//! `message` is a fixed, readable sentence that states the cause and the next
//! action. `detail` carries the broker text or other context. Neither field may
//! ever contain a secret, an access token or a URL with `access_token`.

use serde::Serialize;

/// Closed set of error kinds understood by the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    /// No active Kite session.
    NotLoggedIn,
    /// The master contract is not loaded yet.
    InstrumentsNotReady,
    /// Input failed validation (bad quantity, tick, symbol, setting value).
    Validation,
    /// The operation is already running (single flight).
    Busy,
    /// Kite rejected the request with an error envelope.
    Kite,
    /// Kite answered HTTP 429 or a local limiter refused.
    RateLimited,
    /// Kite answered 403 or `TokenException`.
    SessionDead,
    /// Timeout, connect error, 5xx or another transport failure.
    Network,
    /// A bug or an unexpected local failure (database, keyring, IO).
    Internal,
    /// `set_mode` was called with an `expectedCurrent` that no longer holds.
    StaleExpectation,
    /// A requested row (order, symbol, instrument) does not exist.
    NotFound,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::NotLoggedIn => "notLoggedIn",
            ErrorKind::InstrumentsNotReady => "instrumentsNotReady",
            ErrorKind::Validation => "validation",
            ErrorKind::Busy => "busy",
            ErrorKind::Kite => "kite",
            ErrorKind::RateLimited => "rateLimited",
            ErrorKind::SessionDead => "sessionDead",
            ErrorKind::Network => "network",
            ErrorKind::Internal => "internal",
            ErrorKind::StaleExpectation => "staleExpectation",
            ErrorKind::NotFound => "notFound",
        }
    }
}

/// The one error type returned across module boundaries and over IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{kind:?}: {message}")]
pub struct AppError {
    pub kind: ErrorKind,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Result alias used throughout the crate.
pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), detail: None }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn not_logged_in() -> Self {
        Self::new(ErrorKind::NotLoggedIn, "You are not logged in to Kite. Open Settings and log in.")
    }

    pub fn instruments_not_ready() -> Self {
        Self::new(
            ErrorKind::InstrumentsNotReady,
            "The master contract is not loaded yet. Open Instruments and download it.",
        )
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Validation, message)
    }

    pub fn busy(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Busy, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Network, message)
    }

    /// `set_mode` precondition failed; `actual` is the current mode word.
    pub fn stale_expectation(actual: &str) -> Self {
        Self::new(
            ErrorKind::StaleExpectation,
            "The mode changed before this request arrived. Check the current mode and try again.",
        )
        .with_detail(actual.to_string())
    }

    /// Placeholder returned by skeleton code until the owning agent implements it.
    /// Kind is `internal` so the UI shows it as an unexpected failure.
    pub fn not_implemented(what: &str) -> Self {
        Self::new(ErrorKind::Internal, format!("Not implemented yet: {what}."))
    }

    /// True when this error is the skeleton placeholder.
    pub fn is_not_implemented(&self) -> bool {
        self.kind == ErrorKind::Internal && self.message.starts_with("Not implemented yet")
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::internal("A database operation failed.").with_detail(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::internal("A file operation failed.").with_detail(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::internal("Could not read or write JSON.").with_detail(e.to_string())
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> Self {
        AppError::internal("A window operation failed.").with_detail(e.to_string())
    }
}

impl From<tokio::task::JoinError> for AppError {
    fn from(e: tokio::task::JoinError) -> Self {
        AppError::internal("A background task failed.").with_detail(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_kind_message_detail() {
        let e = AppError::validation("Quantity must be a multiple of the lot size.").with_detail("lot 75");
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["kind"], "validation");
        assert_eq!(v["message"], "Quantity must be a multiple of the lot size.");
        assert_eq!(v["detail"], "lot 75");

        let e = AppError::not_logged_in();
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["kind"], "notLoggedIn");
        assert!(v.get("detail").is_none());
    }

    #[test]
    fn kind_strings_match_serde() {
        for k in [
            ErrorKind::NotLoggedIn,
            ErrorKind::InstrumentsNotReady,
            ErrorKind::Validation,
            ErrorKind::Busy,
            ErrorKind::Kite,
            ErrorKind::RateLimited,
            ErrorKind::SessionDead,
            ErrorKind::Network,
            ErrorKind::Internal,
            ErrorKind::StaleExpectation,
            ErrorKind::NotFound,
        ] {
            assert_eq!(serde_json::to_value(k).unwrap(), k.as_str());
        }
    }
}
