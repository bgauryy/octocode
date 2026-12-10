//! API keys for the CLIs on the CLI side of the agent panel. A key lives only in the OS
//! credential store; `[cli_chat.keys]` keeps the reference that names its current generation,
//! so `config.toml` never holds the key, and a replaced or removed key is collected by the
//! vault's reclaim like a profile's.
use std::path::Path;

use anyhow::Result;
use sha2::{Digest, Sha256};

use super::credentials::CredentialState;
use super::executable::add_field;
use super::{PersonalSettings, vault};

/// The vault entry of `executable`'s key under `reference`, bound to this tinyeditor home.
fn vault_key(home: &Path, executable: &str, reference: &str) -> String {
    let mut hash = Sha256::new();
    add_field(&mut hash, home.as_os_str().as_encoded_bytes());
    for field in ["cli", executable, reference] {
        add_field(&mut hash, field.as_bytes());
    }
    hex::encode(hash.finalize())
}

/// The key stored for `executable` under `reference` (`[cli_chat.keys]`), read where the CLI
/// is launched, off the UI thread. `None` when the store has no entry for it.
/// `home` is canonicalized as [`PersonalSettings::load`] does, so both hash one path.
pub fn read_cli_key(home: &Path, executable: &str, reference: &str) -> Result<Option<String>> {
    let home = home.canonicalize().or_else(|_| std::path::absolute(home))?;
    vault::read(&vault_key(&home, executable, reference))
}

impl PersonalSettings {
    /// Stores `secret` as `executable`'s key, replacing any earlier one, or with `None` forgets
    /// it. The key goes to the OS credential store; `config.toml` gets only its reference.
    pub fn set_cli_key(&mut self, executable: &str, secret: Option<&str>) -> Result<()> {
        let _lock = self.lock_for_edit()?;
        let mut cli = self.config.cli_chat.clone();
        cli.keys.remove(executable);
        if let Some(secret) = secret {
            let reference = vault::new_reference(&self.home, &format!("cli/{executable}"))?;
            vault::register(
                &self.home,
                &vault_key(&self.home, executable, &reference),
                secret,
            )?;
            cli.keys.insert(executable.to_owned(), reference);
        }
        self.apply_edit(|doc| super::cli_chat::write(doc, &cli))
    }

    /// Whether a key is stored for `executable`: `Missing` when none was saved or the store
    /// lost it, `Locked` when the store cannot be read now.
    pub fn cli_key_state(&self, executable: &str) -> CredentialState {
        let Some(reference) = self.config.cli_chat.keys.get(executable) else {
            return CredentialState::Missing;
        };
        match read_cli_key(&self.home, executable, reference) {
            Ok(Some(_)) => CredentialState::Present,
            Ok(None) => CredentialState::Missing,
            Err(_) => CredentialState::Locked,
        }
    }

    /// The vault entries `[cli_chat.keys]` still names, kept by reclaim.
    pub(super) fn cli_live_keys(&self) -> impl Iterator<Item = String> + '_ {
        self.config
            .cli_chat
            .keys
            .iter()
            .map(|(executable, reference)| vault_key(&self.home, executable, reference))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is bound to its home, its CLI and its generation; reclaim keeps exactly the
    /// generations `[cli_chat.keys]` names. (The OS store itself is not touched here.)
    #[test]
    fn cli_keys_are_bound_to_home_cli_and_generation() {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let key = vault_key(home.path(), "codex", "cli/codex/a");
        assert_ne!(key, vault_key(other.path(), "codex", "cli/codex/a"));
        assert_ne!(key, vault_key(home.path(), "claude", "cli/codex/a"));
        assert_ne!(key, vault_key(home.path(), "codex", "cli/codex/b"));
        assert_eq!(key.len(), 64, "the vault index keeps 64-hex keys only");

        let mut settings = PersonalSettings::load(home.path()).unwrap();
        let mut cli = settings.config.cli_chat.clone();
        cli.keys.insert("codex".into(), "cli/codex/a".into());
        settings.set_cli_chat(&cli).unwrap();
        let text = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
        assert!(
            text.contains("[cli_chat.keys]") && text.contains("cli/codex/a"),
            "{text}"
        );
        // The settings hash their canonical home, as the launcher's read does.
        let canonical = home.path().canonicalize().unwrap();
        let key = vault_key(&canonical, "codex", "cli/codex/a");
        assert_eq!(settings.cli_live_keys().collect::<Vec<_>>(), [key]);
    }
}
