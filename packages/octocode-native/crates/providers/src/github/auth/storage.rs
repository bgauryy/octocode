use super::normalize_host;
use octocode_github::{ProviderError, ProviderErrorKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) fn delete_platform_credential(host: &str) -> Result<(), ProviderError> {
    on_own_thread(|thread| {
        let Ok(entry) = platform_entry(thread, host) else {
            return Ok(());
        };
        match entry.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_store_error(error)),
        }
    })
}

/// Proof of running inside [`on_own_thread`]: [`platform_entry`] asks for it.
struct OwnThread(());

/// Run one platform store operation on a thread of its own and wait for it.
/// The Linux store's blocking client drives a tokio runtime, and tokio panics
/// when that starts on a thread already driving one: a login, refresh or
/// logout runs inside the CLI's. The wait holds no `.await`: a refresh that
/// spent its single-use token saves the answer before anything can cancel it.
fn on_own_thread<T: Send>(
    operation: impl FnOnce(&OwnThread) -> Result<T, ProviderError> + Send,
) -> Result<T, ProviderError> {
    let failed = || {
        ProviderError::new(
            ProviderErrorKind::CredentialStoreUnavailable,
            "secure credential store operation failed",
        )
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("credential-store".into())
            .spawn_scoped(scope, || operation(&OwnThread(())))
            .map_err(|_| failed())?
            .join()
            .unwrap_or_else(|_| Err(failed()))
    })
}

/// The `octocode` keychain entry for `host` in the platform credential store.
fn platform_entry(_: &OwnThread, host: &str) -> Result<keyring_core::Entry, ProviderError> {
    use keyring_core::api::CredentialStoreApi;
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    #[cfg(target_os = "linux")]
    let store = zbus_secret_service_keyring_store::Store::new();
    #[cfg(windows)]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = host;
        return Err(ProviderError::new(
            ProviderErrorKind::CredentialStoreUnavailable,
            "no secure credential store is available on this platform",
        ));
    }
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    {
        let store = store.map_err(|_| {
            ProviderError::new(
                ProviderErrorKind::CredentialStoreUnavailable,
                "secure credential store is unavailable",
            )
        })?;
        store.build("octocode", host, None).map_err(map_store_error)
    }
}

/// Hosts whose platform entry this process found missing. The platform store
/// only keeps logins older versions made: a login now writes the home store,
/// which is read first, so a missing entry stays missing unless this process
/// writes one ([`store_platform_credential`]). Each request of a host with no
/// home login (a gh CLI user) then asks the keychain once per process, not
/// once per request.
static MISSING: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

fn missing() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    MISSING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn load_stored_credentials(
    host: &str,
) -> Result<Option<StoredCredentials>, ProviderError> {
    unless_missing(host, load_platform_password)
}

/// The credentials `load` reads for `host`, unless this process found its
/// entry missing ([`MISSING`]).
fn unless_missing(
    host: &str,
    load: impl FnOnce(&str) -> Result<Option<String>, ProviderError>,
) -> Result<Option<StoredCredentials>, ProviderError> {
    let host = normalize_host(host);
    if missing().contains(&host) {
        return Ok(None);
    }
    let stored = load(&host)?.and_then(|blob| parse_stored_blob(&blob));
    if stored.is_none() {
        missing().insert(host);
    }
    Ok(stored)
}

/// A keychain blob as credentials: the stored JSON record. Anything else is no
/// credential, and the next login overwrites it.
fn parse_stored_blob(blob: &str) -> Option<StoredCredentials> {
    serde_json::from_str(blob).ok()
}

fn load_platform_password(host: &str) -> Result<Option<String>, ProviderError> {
    on_own_thread(
        |thread| match platform_entry(thread, &normalize_host(host))?.get_password() {
            Ok(secret) if !secret.trim().is_empty() => Ok(Some(secret)),
            Ok(_) | Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_store_error(error)),
        },
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredCredentials {
    pub hostname: String,
    pub username: String,
    pub token: OAuthToken,
    pub git_protocol: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthToken {
    pub token: String,
    pub token_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scopes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token_expires_at: Option<String>,
}

impl std::fmt::Debug for OAuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthToken")
            .field("token", &"[REDACTED]")
            .field("token_type", &self.token_type)
            .field("scopes", &self.scopes)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("refresh_token_expires_at", &self.refresh_token_expires_at)
            .finish()
    }
}

pub(crate) fn store_platform_credential(
    credentials: &StoredCredentials,
) -> Result<(), ProviderError> {
    let payload = serde_json::to_string(credentials).map_err(|_| {
        ProviderError::new(
            ProviderErrorKind::CredentialStoreUnavailable,
            "failed to encode stored credentials",
        )
    })?;
    set_platform_password(&credentials.hostname, &payload)
}

fn set_platform_password(host: &str, payload: &str) -> Result<(), ProviderError> {
    on_own_thread(|thread| {
        platform_entry(thread, host)?
            .set_password(payload)
            .map_err(map_store_error)
    })?;
    missing().remove(&normalize_host(host));
    Ok(())
}

fn map_store_error(error: keyring_core::Error) -> ProviderError {
    let kind = if matches!(error, keyring_core::Error::NoEntry) {
        ProviderErrorKind::NotFound
    } else {
        ProviderErrorKind::CredentialStoreUnavailable
    };
    ProviderError::new(kind, "secure credential store operation failed")
}

#[cfg(test)]
mod tests;
