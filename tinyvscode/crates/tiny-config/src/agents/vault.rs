use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, anyhow};

use super::settings::{persist, refuse_symlink};

const SERVICE: &str = "tinyeditor.agent";

fn entry(key: &str) -> Result<keyring_core::Entry> {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    use keyring_core::api::CredentialStoreApi;
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    #[cfg(target_os = "linux")]
    let store = zbus_secret_service_keyring_store::Store::new();
    #[cfg(windows)]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    {
        let store = store.map_err(|_| anyhow!("the OS credential store is unavailable"))?;
        store.build(SERVICE, key, None).map_err(|_| unavailable())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (SERVICE, key);
        Err(unavailable())
    }
}

pub(super) fn read(key: &str) -> Result<Option<String>> {
    let value = match entry(key)?.get_password() {
        Ok(value) => value,
        Err(keyring_core::Error::NoEntry) => return Ok(None),
        Err(_) => return Err(unavailable()),
    };
    Ok((!value.trim().is_empty()).then_some(value))
}

pub(super) fn write(key: &str, secret: &str) -> Result<()> {
    if secret.trim().is_empty() || secret.chars().any(char::is_control) {
        return Err(anyhow!("enter a nonempty, single-line credential"));
    }
    entry(key)?.set_password(secret).map_err(|_| unavailable())
}

pub(super) fn remove(key: &str) -> Result<()> {
    match entry(key)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(_) => Err(unavailable()),
    }
}

fn unavailable() -> anyhow::Error {
    anyhow!("unlock the OS credential store and try again")
}

/// The suffix only identifies a generation. No credential material is written to this file.
pub(super) fn new_reference(home: &Path, prefix: &str) -> Result<String> {
    let nonce = tempfile::Builder::new().rand_bytes(32).tempfile_in(home)?;
    let suffix = nonce
        .path()
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .and_then(|name| name.strip_prefix(".tmp"))
        .ok_or_else(|| anyhow!("could not generate a credential reference"))?;
    Ok(format!("{prefix}/{suffix}"))
}

const VAULT_INDEX: &str = "credential-generations";

pub(super) fn register(home: &Path, key: &str, secret: &str) -> Result<()> {
    let mut keys = vault_index(home)?;
    keys.insert(key.to_owned());
    // Record the generation first so an interrupted write can be collected.
    write_vault_index(home, &keys)?;
    write(key, secret)
}

pub(super) fn reclaim(home: &Path, live: &BTreeSet<String>) {
    let Ok(mut keys) = vault_index(home) else {
        return;
    };
    let before = keys.len();
    keys.retain(|key| live.contains(key) || remove(key).is_err());
    if before != keys.len() {
        // The original list remains readable if its replacement fails.
        let _ = write_vault_index(home, &keys);
    }
}

fn vault_index(home: &Path) -> Result<BTreeSet<String>> {
    let path = home.join(VAULT_INDEX);
    refuse_symlink(&path)?;
    match fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter(|key| key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_owned)
            .collect()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(err) => Err(err).context("could not read credential generation metadata"),
    }
}

fn write_vault_index(home: &Path, keys: &BTreeSet<String>) -> Result<()> {
    let mut data = String::new();
    for key in keys {
        data.push_str(key);
        data.push('\n');
    }
    persist(home, VAULT_INDEX, data.as_bytes())
}
