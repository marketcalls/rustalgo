//! The `settings` table and broker configuration rules (spec section 4).
//!
//! Only non-secret values live here. The API secret and the access token live
//! in the OS credential store (`crate::secrets`).

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, AppResult};
use crate::types::BrokerConfigView;

use super::Db;

/// Setting keys.
pub mod keys {
    /// Kite API key (not a secret, but shown masked).
    pub const KITE_API_KEY: &str = "kite_api_key";
    /// Redirect URL registered on the Kite developer console.
    pub const KITE_REDIRECT_URL: &str = "kite_redirect_url";
    /// Last dashboard instrument chosen by the user, as `EXCHANGE:SYMBOL`.
    pub const DASHBOARD_INSTRUMENT: &str = "dashboard_instrument";
}

/// Default redirect URL (same as OpenAlgo, so an existing Kite developer app works).
pub const DEFAULT_REDIRECT_URL: &str = "http://127.0.0.1:5000/zerodha/callback";

/// Help text for the redirect URL field.
pub const REDIRECT_URL_HELP: &str =
    "This must exactly match the redirect URL registered on the Kite developer console.";

/// Reads one setting.
pub fn get(conn: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

/// Inserts or replaces one setting.
pub fn set(conn: &Connection, key: &str, value: &str, now_ms: i64) -> AppResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value, updated_at_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at_ms = excluded.updated_at_ms",
        params![key, value, now_ms],
    )?;
    Ok(())
}

/// Deletes one setting (no error when absent).
pub fn delete(conn: &Connection, key: &str) -> AppResult<()> {
    conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
    Ok(())
}

/// Trims and validates an API key: non-empty, no whitespace or control characters.
pub fn validate_api_key(input: &str) -> AppResult<String> {
    let key = input.trim();
    if key.is_empty() {
        return Err(AppError::validation("Enter the API key from the Kite developer console."));
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::validation("The API key must not contain spaces or control characters."));
    }
    Ok(key.to_string())
}

/// Trims and validates an API secret with the same character rules as the key.
pub fn validate_api_secret(input: &str) -> AppResult<String> {
    let secret = input.trim();
    if secret.is_empty() {
        return Err(AppError::validation("Enter the API secret from the Kite developer console."));
    }
    if secret.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::validation("The API secret must not contain spaces or control characters."));
    }
    Ok(secret.to_string())
}

/// Trims and validates the redirect URL: an absolute http or https URL with a host.
pub fn validate_redirect_url(input: &str) -> AppResult<String> {
    let s = input.trim();
    let parsed = url::Url::parse(s)
        .map_err(|_| AppError::validation(format!("The redirect URL is not a valid URL. {REDIRECT_URL_HELP}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(AppError::validation(format!(
            "The redirect URL must start with http:// or https://. {REDIRECT_URL_HELP}"
        )));
    }
    // A redirect on a Kite host would capture the login pages themselves.
    if parsed.host_str().is_some_and(crate::kite::login_window::is_kite_host) {
        return Err(AppError::validation(format!(
            "The redirect URL cannot be a Zerodha or Kite address. {REDIRECT_URL_HELP}"
        )));
    }
    Ok(s.to_string())
}

/// First 6 characters plus `********`.
pub fn mask_api_key(key: &str) -> String {
    let head: String = key.chars().take(6).collect();
    format!("{head}********")
}

/// Non-secret broker settings.
#[derive(Clone, PartialEq, Eq)]
pub struct BrokerSettings {
    pub api_key: Option<String>,
    pub redirect_url: String,
}

impl std::fmt::Debug for BrokerSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokerSettings")
            .field("api_key", &self.api_key.as_deref().map(mask_api_key))
            .field("redirect_url", &self.redirect_url)
            .finish()
    }
}

impl BrokerSettings {
    /// The view returned over IPC. `api_secret_set` comes from the credential store.
    pub fn view(&self, api_secret_set: bool) -> BrokerConfigView {
        BrokerConfigView {
            api_key_masked: self.api_key.as_deref().map(mask_api_key),
            api_key_set: self.api_key.is_some(),
            api_secret_set,
            redirect_url: self.redirect_url.clone(),
            default_redirect_url: DEFAULT_REDIRECT_URL.to_string(),
        }
    }
}

/// Loads the broker settings, applying the default redirect URL.
pub fn load_broker_settings(conn: &Connection) -> AppResult<BrokerSettings> {
    Ok(BrokerSettings {
        api_key: get(conn, keys::KITE_API_KEY)?.filter(|k| !k.is_empty()),
        redirect_url: get(conn, keys::KITE_REDIRECT_URL)?
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| DEFAULT_REDIRECT_URL.to_string()),
    })
}

impl Db {
    /// Reads one setting on a read connection.
    pub async fn get_setting(&self, key: &'static str) -> AppResult<Option<String>> {
        self.read(move |c| get(c, key)).await
    }

    /// Writes one setting through the writer.
    pub async fn set_setting(&self, key: &'static str, value: String, now_ms: i64) -> AppResult<()> {
        self.write(move |tx| set(tx, key, &value, now_ms)).await
    }

    /// Loads the broker settings.
    pub async fn broker_settings(&self) -> AppResult<BrokerSettings> {
        self.read(load_broker_settings).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::temp_db;

    #[test]
    fn api_key_rules() {
        assert_eq!(validate_api_key("  abc123xyz  ").unwrap(), "abc123xyz");
        assert!(validate_api_key("").is_err());
        assert!(validate_api_key("abc 123").is_err());
        assert!(validate_api_key("abc\u{0007}").is_err());
        assert_eq!(mask_api_key("abcdefghij"), "abcdef********");
        assert_eq!(mask_api_key("abc"), "abc********");
    }

    #[test]
    fn redirect_rules() {
        assert!(validate_redirect_url(DEFAULT_REDIRECT_URL).is_ok());
        assert!(validate_redirect_url("ftp://x/y").is_err());
        assert!(validate_redirect_url("not a url").is_err());
        assert!(validate_redirect_url("https://kite.zerodha.com/connect/finish").is_err());
        assert!(validate_redirect_url("https://api.kite.trade/cb").is_err());
    }

    #[tokio::test]
    async fn settings_round_trip() {
        let (_dir, db, _clock) = temp_db();
        let s = db.broker_settings().await.unwrap();
        assert_eq!(s.api_key, None);
        assert_eq!(s.redirect_url, DEFAULT_REDIRECT_URL);
        db.set_setting(keys::KITE_API_KEY, "abcdefgh12".into(), 5).await.unwrap();
        db.set_setting(keys::KITE_API_KEY, "abcdefgh13".into(), 6).await.unwrap();
        let s = db.broker_settings().await.unwrap();
        assert_eq!(s.api_key.as_deref(), Some("abcdefgh13"));
        let v = s.view(true);
        assert_eq!(v.api_key_masked.as_deref(), Some("abcdef********"));
        assert!(v.api_secret_set);
        assert!(!format!("{s:?}").contains("gh13"));
    }
}
