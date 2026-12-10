//! tinyeditor's own `models.json` (`<home>/models.json`, Pi's schema) and the order the model
//! catalogs are linked in: tinyeditor's file first, then the Pi source (a picked file or Pi's
//! own). A provider ID declared by an earlier file shadows the same ID in a later one.
//!
//! tinyeditor's file never holds a key: its `apiKey` is a reference, `keychain:<ref>` (the key
//! is in the OS keychain, bound to this home, the provider, its endpoint and dialect) or
//! `env:<NAME>`. A literal key there is refused and its provider is left out.
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::pi_import::{self, Source};
use super::settings::refuse_symlink;
use super::{AgentProfile, PersonalSettings, PiSourceStatus, valid_env_name, valid_ref};
use crate::Config;

mod edit;
#[cfg(test)]
mod tests;

pub use edit::{CatalogKey, CatalogMove, CatalogProvider};

/// The file's name in the tinyeditor home.
pub(crate) const FILE: &str = "models.json";

/// Why a provider of tinyeditor's file was left out for its `apiKey`.
pub(super) const PLAINTEXT: &str = "tinyeditor's models.json takes only \"keychain:<ref>\" or \
     \"env:<NAME>\" as apiKey; store the key from Settings";

/// The `models.json` a linked profile came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CatalogSource {
    /// `<home>/models.json`, edited on Settings → API Providers & Models.
    Tinyeditor,
    /// A `models.json` the person picked for the Pi source.
    File,
    /// Pi's own `~/.pi/agent/models.json`.
    Pi,
}

impl CatalogSource {
    /// The word a picker or list shows for the source.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tinyeditor => "tinyeditor",
            Self::File => "file",
            Self::Pi => "pi",
        }
    }
}

/// Where a linked profile came from: the catalog file and the provider ID in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogLink {
    pub source: CatalogSource,
    pub provider: String,
}

pub(super) enum KeyRef<'a> {
    Keychain(&'a str),
    Env(&'a str),
}

/// The reference an `apiKey` of tinyeditor's file holds; `None` for anything else (a key).
pub(super) fn key_ref(raw: &str) -> Option<KeyRef<'_>> {
    if let Some(reference) = raw.strip_prefix("keychain:") {
        return valid_ref(reference).then_some(KeyRef::Keychain(reference));
    }
    let name = raw.strip_prefix("env:")?;
    valid_env_name(name).then_some(KeyRef::Env(name))
}

/// A provider whose `apiKey` (or a model's) is not a reference.
fn holds_key(provider: &Value) -> bool {
    let literal = |value: &Value| {
        value
            .get("apiKey")
            .is_some_and(|key| key.as_str().and_then(key_ref).is_none())
    };
    literal(provider)
        || provider["models"]
            .as_array()
            .is_some_and(|models| models.iter().any(|model| model.get("apiKey").is_some()))
}

/// Reads tinyeditor's file: `None` when there is none.
pub(super) fn read_own(path: &Path) -> Result<Option<Value>> {
    refuse_symlink(path)?;
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("Could not read {}", path.display())),
    };
    let data: Value = serde_json::from_str(&text).map_err(|error| {
        anyhow!(
            "Invalid {} at line {}, column {}",
            path.display(),
            error.line(),
            error.column()
        )
    })?;
    if !data["providers"].is_object() {
        return Err(anyhow!("{} needs a providers object", path.display()));
    }
    Ok(Some(data))
}

/// Marks `profile` as linked from `source`'s `provider_id`, and binds the key reference of
/// tinyeditor's file to it.
pub(super) fn link(
    path: &Path,
    source: CatalogSource,
    provider_id: &str,
    profile: &mut AgentProfile,
    provider: &Value,
) {
    let mut binding = Sha256::new();
    binding.update(path.as_os_str().as_encoded_bytes());
    binding.update([0]);
    binding.update(provider_id.as_bytes());
    profile.pi_source_id = Some(hex::encode(binding.finalize()));
    if let Some(models) = provider["models"].as_array() {
        for model in models {
            if let (Some(id), Some(size)) = (model["id"].as_str(), model["contextWindow"].as_u64())
                && size > 0
                && profile.models.iter().any(|m| m == id)
            {
                profile.model_windows.entry(id.to_owned()).or_insert(size);
            }
        }
    }
    profile.catalog = Some(CatalogLink {
        source,
        provider: provider_id.to_owned(),
    });
    if source == CatalogSource::Tinyeditor
        && let Some(KeyRef::Keychain(reference)) = provider["apiKey"].as_str().and_then(key_ref)
    {
        profile.credential_ref = Some(reference.to_owned());
    }
}

/// Whether two paths name one file (a path that does not resolve is compared as written).
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    resolve(a) == resolve(b)
}

/// The name a profile's key is bound to: a key of tinyeditor's file belongs to its provider,
/// whatever the linked profile is called.
pub(super) fn binding_id<'a>(id: &'a str, profile: &'a AgentProfile) -> &'a str {
    match &profile.catalog {
        Some(link) if link.source == CatalogSource::Tinyeditor => &link.provider,
        _ => id,
    }
}

/// What linking tinyeditor's file added, and the provider IDs it declares (they shadow later
/// files).
#[derive(Default)]
pub(crate) struct Own {
    pub status: PiSourceStatus,
    pub error: Option<String>,
    pub providers: BTreeSet<String>,
}

/// Links the providers of `<home>/models.json` into `config`.
pub(crate) fn link_own(config: &mut Config, home: &Path) -> Own {
    let path = home.join(FILE);
    let mut own = Own {
        status: PiSourceStatus {
            path: Some(path.clone()),
            ..PiSourceStatus::default()
        },
        ..Own::default()
    };
    let data = match read_own(&path) {
        Ok(Some(data)) => data,
        Ok(None) => return own,
        Err(err) => {
            own.error = Some(format!("{err:#}"));
            return own;
        }
    };
    let mut providers = data["providers"].as_object().cloned().unwrap_or_default();
    own.providers = providers.keys().cloned().collect();
    let refused: Vec<String> = providers
        .iter()
        .filter(|(_, provider)| holds_key(provider))
        .map(|(id, _)| id.clone())
        .collect();
    providers.retain(|id, _| !refused.contains(id));
    if !refused.is_empty() {
        own.error = Some(format!(
            "{}: {} left out. {PLAINTEXT}.",
            path.display(),
            refused.join(", ")
        ));
    }
    let plan = pi_import::project(
        &Value::Object(providers),
        &config.agent.profiles,
        Source::Tinyeditor,
        |_, provider_id, profile, provider| {
            link(
                &path,
                CatalogSource::Tinyeditor,
                provider_id,
                profile,
                provider,
            );
        },
    );
    match plan {
        Ok(plan) => {
            let skipped = plan.report().notices.iter().filter(|n| n.skipped).count();
            let profiles = plan.into_profiles();
            own.status.found = true;
            own.status.providers = own.providers.len();
            own.status.models = profiles.values().map(|profile| profile.models.len()).sum();
            own.status.skipped = skipped + refused.len();
            config.agent.profiles.extend(profiles);
        }
        Err(err) => own.error = Some(format!("{err:#}")),
    }
    own
}

impl PersonalSettings {
    /// tinyeditor's own `models.json`, in this settings home.
    #[must_use]
    pub fn catalog_path(&self) -> PathBuf {
        self.home.join(FILE)
    }

    /// Refuses an edit of tinyeditor's file while the Pi source reads it as a Pi file.
    pub(super) fn ensure_catalog_editable(&self) -> Result<()> {
        if self
            .pi_source
            .path
            .as_deref()
            .is_some_and(|pi| same_file(pi, &self.catalog_path()))
        {
            anyhow::bail!(
                "The Pi source reads {} as a Pi file. Point it elsewhere to edit tinyeditor's \
                 providers here.",
                self.catalog_path().display()
            );
        }
        Ok(())
    }

    /// The source a linked profile came from; `None` for a profile of `config.toml`.
    #[must_use]
    pub fn profile_source(&self, id: &str) -> Option<CatalogSource> {
        let profile = self.config.agent.profiles.get(id)?;
        profile.catalog.as_ref().map(|link| link.source)
    }

    /// The vault entry the `keychain:<ref>` of tinyeditor's provider `id` names, bound like a
    /// profile's key to the provider's endpoint and dialect.
    pub(super) fn provider_key(
        &self,
        id: &str,
        provider: &Value,
        reference: &str,
    ) -> Result<String> {
        let model = serde_json::json!({"id": "-"});
        let (mut profile, _) = pi_import::model_profile(id, provider, &model, Source::Tinyeditor)
            .map_err(|e| anyhow!(e))?;
        profile.credential_ref = Some(reference.to_owned());
        profile.catalog = Some(CatalogLink {
            source: CatalogSource::Tinyeditor,
            provider: id.to_owned(),
        });
        self.profile_key(id, &profile)?
            .context("the provider has no credential binding")
    }

    /// The vault entries tinyeditor's file names, for reclaim to keep. `None` while one of its
    /// references cannot be bound (an unreadable file, an invalid endpoint): reclaim then
    /// removes nothing, so a half-edited file never costs a stored key.
    pub(super) fn catalog_live_keys(&self) -> Option<Vec<String>> {
        let data = match read_own(&self.catalog_path()) {
            Ok(Some(data)) => data,
            Ok(None) => return Some(Vec::new()),
            Err(_) => return None,
        };
        let mut keys = Vec::new();
        for (id, provider) in data["providers"].as_object()? {
            if let Some(KeyRef::Keychain(reference)) = provider["apiKey"].as_str().and_then(key_ref)
            {
                keys.push(self.provider_key(id, provider, reference).ok()?);
            }
        }
        Some(keys)
    }
}
