//! Writes to tinyeditor's `models.json`: a provider added, changed or removed on Settings, and
//! the API profiles of `config.toml` moved into it. Every write holds the settings lock, reads
//! the file afresh, and replaces it atomically (`0600`).
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

use super::super::pi_import::{self, Source};
use super::super::settings::{ensure_table, persist};
use super::super::{
    AgentKind, AgentProfile, ApiWire, AuthKind, PersonalSettings, canonical_endpoint,
    valid_env_name, validate_id, vault,
};
use super::{CatalogSource, FILE, KeyRef, key_ref, link, read_own};

/// Where a provider of tinyeditor's file gets its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogKey {
    /// No key: a server on this machine (loopback).
    None,
    /// The OS keychain (`keychain:<ref>`); a saved key is kept until a new one replaces it.
    Keychain,
    /// The named environment variable (`env:<NAME>`).
    Env(String),
}

/// One provider of tinyeditor's file, as the Settings editor shows and saves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogProvider {
    pub base_url: String,
    pub wire: ApiWire,
    pub models: Vec<String>,
    pub key: CatalogKey,
}

/// What "Move to models.json" did: the profiles moved, and those kept with the reason.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CatalogMove {
    pub moved: Vec<String>,
    pub kept: Vec<(String, &'static str)>,
}

/// Pi's name for a dialect, as `api` holds it.
const fn pi_api(wire: ApiWire) -> &'static str {
    match wire {
        ApiWire::OpenAiChat => "openai-completions",
        ApiWire::OpenAiResponses => "openai-responses",
        ApiWire::AnthropicMessages => "anthropic-messages",
        ApiWire::GeminiGenerateContent => "google-generative-ai",
    }
}

impl PersonalSettings {
    /// tinyeditor's provider `id` as the editor shows it, from its linked profiles (no file
    /// read). `None` when tinyeditor's file links no profile for it.
    #[must_use]
    pub fn catalog_provider(&self, id: &str) -> Option<CatalogProvider> {
        let mut linked = self.config.agent.profiles.values().filter(|profile| {
            profile
                .catalog
                .as_ref()
                .is_some_and(|link| link.source == CatalogSource::Tinyeditor && link.provider == id)
        });
        let first = linked.next()?;
        let mut models = first.models.clone();
        models.extend(linked.flat_map(|profile| profile.models.iter().cloned()));
        Some(CatalogProvider {
            base_url: first.base_url.clone().unwrap_or_default(),
            wire: first.wire.unwrap_or(ApiWire::OpenAiChat),
            models,
            key: match first.auth {
                AuthKind::Env => CatalogKey::Env(first.api_key_env.clone().unwrap_or_default()),
                AuthKind::None => CatalogKey::None,
                _ => CatalogKey::Keychain,
            },
        })
    }

    /// Adds or replaces provider `id` in tinyeditor's file. With `secret`, the key is stored
    /// in the OS keychain and the file gets only its reference.
    pub fn save_catalog_provider(
        &mut self,
        id: &str,
        provider: &CatalogProvider,
        secret: Option<&str>,
    ) -> Result<()> {
        validate_id(id)?;
        ensure!(
            !provider.models.is_empty(),
            "add at least one model ID (Discover fills more once the provider is saved)"
        );
        self.ensure_catalog_editable()?;
        let _lock = self.lock_for_edit()?;
        let mut data = read_own(&self.catalog_path())?.unwrap_or_else(|| json!({"providers": {}}));
        let providers = data["providers"]
            .as_object_mut()
            .context("no providers object")?;
        let mut entry = providers
            .get(id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let kept = entry.remove("apiKey");
        fill(&mut entry, provider);
        let mut reference = None;
        match &provider.key {
            CatalogKey::None => {}
            CatalogKey::Env(name) => {
                ensure!(
                    valid_env_name(name),
                    "enter a valid environment variable name"
                );
                entry.insert("apiKey".into(), json!(format!("env:{name}")));
            }
            CatalogKey::Keychain if secret.is_some() => {
                let generation = vault::new_reference(&self.home, &format!("provider/{id}"))?;
                entry.insert("apiKey".into(), json!(format!("keychain:{generation}")));
                reference = Some(generation);
            }
            CatalogKey::Keychain => {
                if let Some(old) = kept.filter(|old| {
                    matches!(old.as_str().and_then(key_ref), Some(KeyRef::Keychain(_)))
                }) {
                    entry.insert("apiKey".into(), old);
                }
            }
        }
        let entry = Value::Object(entry);
        let linked = check(id, &entry)?;
        ensure!(
            provider.key != CatalogKey::None
                || linked
                    .values()
                    .all(|profile| profile.auth == AuthKind::None),
            "a host other than this machine (127.0.0.1) needs a key"
        );
        if let (Some(reference), Some(secret)) = (reference, secret) {
            let key = self.provider_key(id, &entry, &reference)?;
            vault::register(&self.home, &key, secret)?;
        }
        providers.insert(id.to_owned(), entry);
        self.write_catalog(&data)
    }

    /// Removes provider `id` from tinyeditor's file; its stored key is reclaimed.
    pub fn remove_catalog_provider(&mut self, id: &str) -> Result<()> {
        self.ensure_catalog_editable()?;
        let _lock = self.lock_for_edit()?;
        let mut data = read_own(&self.catalog_path())?.context("no models.json to edit")?;
        let providers = data["providers"]
            .as_object_mut()
            .context("no providers object")?;
        ensure!(
            providers.remove(id).is_some(),
            "models.json has no provider {id}"
        );
        self.write_catalog(&data)
    }

    /// Moves every API profile of `config.toml` that `models.json` can hold exactly into
    /// tinyeditor's file, keeping its name and its key reference (the key stays where it is),
    /// and removes it from `config.toml` in the same locked edit. A profile with settings the
    /// file cannot hold (hooks, MCP grants, limits, reasoning) stays, with the reason.
    pub fn move_profiles_to_catalog(&mut self) -> Result<CatalogMove> {
        self.ensure_catalog_editable()?;
        let _lock = self.lock_for_edit()?;
        let mut data = read_own(&self.catalog_path())?.unwrap_or_else(|| json!({"providers": {}}));
        let providers = data["providers"]
            .as_object_mut()
            .context("no providers object")?;
        let mut report = CatalogMove::default();
        for (id, profile) in &self.config.agent.profiles {
            if profile.kind != AgentKind::Api || profile.catalog.is_some() {
                continue;
            }
            if providers.contains_key(id) {
                report.kept.push((
                    id.clone(),
                    "models.json already has a provider with this ID",
                ));
                continue;
            }
            match moved_entry(id, profile) {
                Ok(entry) => {
                    providers.insert(id.clone(), entry);
                    report.moved.push(id.clone());
                }
                Err(reason) => report.kept.push((id.clone(), reason)),
            }
        }
        if report.moved.is_empty() {
            return Ok(report);
        }
        // models.json first: until config.toml drops a moved profile, its entry wins the name
        // and the file's copy waits, so an interrupted move loses nothing.
        persist(&self.home, FILE, &pretty(&data)?)?;
        self.apply_edit(|doc| {
            let agent = ensure_table(doc.as_table_mut(), "agent")?;
            let profiles = ensure_table(agent, "profiles")?;
            for id in &report.moved {
                profiles.remove(id);
            }
            Ok(())
        })?;
        Ok(report)
    }

    fn write_catalog(&mut self, data: &Value) -> Result<()> {
        persist(&self.home, FILE, &pretty(data)?)?;
        self.relink()
    }
}

fn pretty(data: &Value) -> Result<Vec<u8>> {
    let mut text = serde_json::to_vec_pretty(data)?;
    text.push(b'\n');
    Ok(text)
}

/// Sets the endpoint, dialect and models; a model already listed keeps its other fields.
fn fill(entry: &mut Map<String, Value>, provider: &CatalogProvider) {
    let old: BTreeMap<String, Value> = entry
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|model| Some((model["id"].as_str()?.to_owned(), model.clone())))
        .collect();
    let models = provider
        .models
        .iter()
        .map(|id| old.get(id).cloned().unwrap_or_else(|| json!({"id": id})))
        .collect::<Vec<_>>();
    entry.insert("baseUrl".into(), json!(provider.base_url));
    entry.insert("api".into(), json!(pi_api(provider.wire)));
    entry.insert("models".into(), Value::Array(models));
}

/// The profiles the provider links, with no provider or model left out.
fn check(id: &str, entry: &Value) -> Result<BTreeMap<String, AgentProfile>> {
    canonical_endpoint(
        entry["baseUrl"].as_str().unwrap_or_default(),
        entry.get("apiKey").is_none(),
    )?;
    let plan = pi_import::project(
        &json!({ id: entry }),
        &BTreeMap::new(),
        Source::Tinyeditor,
        |_, provider_id, profile, provider| {
            link(
                std::path::Path::new(FILE),
                CatalogSource::Tinyeditor,
                provider_id,
                profile,
                provider,
            );
        },
    )?;
    if let Some(notice) = plan.report().notices.iter().find(|notice| notice.skipped) {
        bail!("{}", notice.description());
    }
    let profiles = plan.into_profiles();
    ensure!(!profiles.is_empty(), "the provider links no profile");
    Ok(profiles)
}

/// The entry of `models.json` that links back as exactly `profile`, under the same name and
/// key binding; the reason it cannot otherwise.
fn moved_entry(id: &str, profile: &AgentProfile) -> Result<Value, &'static str> {
    let (Some(base_url), Some(wire)) = (&profile.base_url, profile.wire) else {
        return Err("the profile has no endpoint or dialect");
    };
    let mut models = profile.models.clone();
    if let Some(default) = &profile.default_model {
        models.retain(|model| model != default);
        models.insert(0, default.clone());
    }
    let model = |id: &String| {
        if profile.adaptive_thinking {
            json!({"id": id, "reasoning": true, "compat": {"forceAdaptiveThinking": true}})
        } else {
            json!({"id": id})
        }
    };
    let mut entry = json!({
        "baseUrl": base_url,
        "api": pi_api(wire),
        "models": models.iter().map(model).collect::<Vec<_>>(),
    });
    match (profile.auth, &profile.credential_ref, &profile.api_key_env) {
        (AuthKind::Keychain, Some(reference), _) => {
            entry["apiKey"] = json!(format!("keychain:{reference}"));
        }
        (AuthKind::Env, _, Some(name)) => entry["apiKey"] = json!(format!("env:{name}")),
        (AuthKind::Keychain | AuthKind::None, None, _) => {}
        _ => return Err("its credential has no models.json form"),
    }
    let mut linked =
        check(id, &entry).map_err(|_| "models.json cannot express its endpoint or models")?;
    let Some(linked) = linked.remove(id).filter(|_| linked.is_empty()) else {
        return Err("its models would link as more than one profile");
    };
    let mut expected = profile.clone();
    expected.models = models;
    expected.default_model = expected.models.first().cloned();
    expected.base_url = canonical(profile.base_url.as_deref());
    expected.pi_source_id.clone_from(&linked.pi_source_id);
    expected.catalog.clone_from(&linked.catalog);
    let linked = AgentProfile {
        base_url: canonical(linked.base_url.as_deref()),
        ..linked
    };
    if linked.base_url != expected.base_url {
        return Err("models.json would send it to another endpoint (Anthropic paths end in /v1)");
    }
    if linked != expected {
        return Err(
            "it uses settings models.json cannot hold (hooks, MCP servers, limits or reasoning)",
        );
    }
    Ok(entry)
}

fn canonical(url: Option<&str>) -> Option<String> {
    url.and_then(|url| canonical_endpoint(url, true).ok())
        .map(String::from)
}
