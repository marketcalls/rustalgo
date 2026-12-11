//! OS credential store wrapper (spec sections 4 and 14).
//!
//! Service `RustAlgo`, accounts:
//! - `kite_api_secret`: `{ "purpose": "kite_api_secret", "apiSecret": "..." }`
//! - `kite_access_token`: `{ "purpose": "kite_access_token", "apiKey": "...", "accessToken": "..." }`
//!
//! Payloads are JSON so a value written for another purpose, or a token issued
//! for a different API key, is never used by mistake. Secrets are returned in
//! `Zeroizing<String>` and never cross IPC or reach logs; `Debug` output of
//! every type here is redacted.
//!
//! keyring 3 needs a native store feature for every platform; without one it
//! silently uses a mock store. Windows uses Credential Manager, macOS the
//! Keychain, and Linux the Secret Service (GNOME Keyring or KWallet) with the
//! kernel keyring as a cache (`linux-native-sync-persistent`). Calls are blocking but fast; call them
//! from `spawn_blocking` when on a hot async path.
//!
//! Persistence on Windows: keyring 3.6 writes Windows Credential Manager
//! entries with `CRED_PERSIST_ENTERPRISE`. On a home machine or a local
//! account this behaves like a local entry. On a domain account with a
//! roaming profile the API secret and the daily access token would roam to
//! other machines the user signs in to. Phase 1 targets a single home
//! machine and accepts this; a domain-joined deployment should store these
//! entries with `CRED_PERSIST_LOCAL_MACHINE` instead.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

/// Credential store service name.
pub const SERVICE: &str = "RustAlgo";
/// Account holding the Kite API secret.
pub const ACCOUNT_API_SECRET: &str = "kite_api_secret";
/// Account holding the Kite access token.
pub const ACCOUNT_ACCESS_TOKEN: &str = "kite_access_token";

const PURPOSE_API_SECRET: &str = "kite_api_secret";
const PURPOSE_ACCESS_TOKEN: &str = "kite_access_token";

/// Raw credential store. Values are opaque strings.
pub trait SecretStore: Send + Sync + 'static {
    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>>;
    fn set(&self, account: &str, value: &str) -> AppResult<()>;
    /// Deletes the entry; absent entries are not an error.
    fn delete(&self, account: &str) -> AppResult<()>;
}

/// The OS credential store (Credential Manager, Keychain or Secret Service).
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

fn keyring_err(op: &str, e: keyring::Error) -> AppError {
    // keyring errors never include the secret value.
    AppError::internal(format!("The system credential store could not {op} a saved credential."))
        .with_detail(e.to_string())
}

impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|e| keyring_err("open", e))?;
        match entry.get_password() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_err("read", e)),
        }
    }

    fn set(&self, account: &str, value: &str) -> AppResult<()> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|e| keyring_err("open", e))?;
        entry.set_password(value).map_err(|e| keyring_err("save", e))
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(|e| keyring_err("open", e))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keyring_err("delete", e)),
        }
    }
}

/// In-memory store for tests.
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, Zeroizing<String>>>,
}

impl SecretStore for MemoryStore {
    fn get(&self, account: &str) -> AppResult<Option<Zeroizing<String>>> {
        Ok(self.map.lock().get(account).cloned())
    }

    fn set(&self, account: &str, value: &str) -> AppResult<()> {
        self.map.lock().insert(account.to_string(), Zeroizing::new(value.to_string()));
        Ok(())
    }

    fn delete(&self, account: &str) -> AppResult<()> {
        self.map.lock().remove(account);
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SecretPayload {
    purpose: String,
    api_secret: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenPayload {
    purpose: String,
    api_key: String,
    access_token: String,
}

/// Typed access to the two Kite credentials.
#[derive(Clone)]
pub struct Secrets {
    store: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(<redacted>)")
    }
}

impl Secrets {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self { store }
    }

    /// The OS credential store.
    pub fn os() -> Self {
        Self::new(Arc::new(KeyringStore))
    }

    /// An in-memory store (tests).
    pub fn memory() -> Self {
        Self::new(Arc::new(MemoryStore::default()))
    }

    /// The API secret, if saved with the right purpose.
    pub fn api_secret(&self) -> AppResult<Option<Zeroizing<String>>> {
        let Some(raw) = self.store.get(ACCOUNT_API_SECRET)? else { return Ok(None) };
        match serde_json::from_str::<SecretPayload>(&raw) {
            Ok(mut p) if p.purpose == PURPOSE_API_SECRET && !p.api_secret.is_empty() => {
                let out = Zeroizing::new(std::mem::take(&mut p.api_secret));
                Ok(Some(out))
            }
            _ => {
                tracing::warn!("ignoring a saved API secret with an unexpected format");
                Ok(None)
            }
        }
    }

    pub fn has_api_secret(&self) -> AppResult<bool> {
        Ok(self.api_secret()?.is_some())
    }

    pub fn set_api_secret(&self, secret: &str) -> AppResult<()> {
        let json = Zeroizing::new(serde_json::to_string(&SecretPayload {
            purpose: PURPOSE_API_SECRET.into(),
            api_secret: secret.to_string(),
        })?);
        self.store.set(ACCOUNT_API_SECRET, &json)
    }

    pub fn delete_api_secret(&self) -> AppResult<()> {
        self.store.delete(ACCOUNT_API_SECRET)
    }

    /// The access token, only when it was issued for `api_key`. A token saved
    /// for another key is treated as absent.
    pub fn access_token(&self, api_key: &str) -> AppResult<Option<Zeroizing<String>>> {
        let Some(raw) = self.store.get(ACCOUNT_ACCESS_TOKEN)? else { return Ok(None) };
        match serde_json::from_str::<TokenPayload>(&raw) {
            Ok(mut p) if p.purpose == PURPOSE_ACCESS_TOKEN && !p.access_token.is_empty() => {
                if p.api_key != api_key {
                    tracing::info!("saved access token belongs to a different API key, ignoring it");
                    return Ok(None);
                }
                Ok(Some(Zeroizing::new(std::mem::take(&mut p.access_token))))
            }
            _ => {
                tracing::warn!("ignoring a saved access token with an unexpected format");
                Ok(None)
            }
        }
    }

    pub fn set_access_token(&self, api_key: &str, access_token: &str) -> AppResult<()> {
        let json = Zeroizing::new(serde_json::to_string(&TokenPayload {
            purpose: PURPOSE_ACCESS_TOKEN.into(),
            api_key: api_key.to_string(),
            access_token: access_token.to_string(),
        })?);
        self.store.set(ACCOUNT_ACCESS_TOKEN, &json)
    }

    pub fn delete_access_token(&self) -> AppResult<()> {
        self.store.delete(ACCOUNT_ACCESS_TOKEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_round_trip_and_purpose_check() {
        let s = Secrets::memory();
        assert!(!s.has_api_secret().unwrap());
        s.set_api_secret("sec123").unwrap();
        assert_eq!(s.api_secret().unwrap().as_deref().map(|v| v.as_str()), Some("sec123"));
        // A value with the wrong purpose is ignored.
        s.store.set(ACCOUNT_API_SECRET, r#"{"purpose":"other","apiSecret":"x"}"#).unwrap();
        assert!(s.api_secret().unwrap().is_none());
        assert_eq!(format!("{s:?}"), "Secrets(<redacted>)");
    }

    #[test]
    fn token_is_bound_to_api_key() {
        let s = Secrets::memory();
        s.set_access_token("key1", "tok1").unwrap();
        assert_eq!(s.access_token("key1").unwrap().as_deref().map(|v| v.as_str()), Some("tok1"));
        assert!(s.access_token("key2").unwrap().is_none());
        s.delete_access_token().unwrap();
        assert!(s.access_token("key1").unwrap().is_none());
        // Deleting twice is fine.
        s.delete_access_token().unwrap();
    }
}
