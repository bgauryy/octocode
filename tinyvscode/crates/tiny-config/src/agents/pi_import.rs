//! Import the compatible subset of Pi's models.json without resolving credentials.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::settings::set_entry;
use super::{AgentProfile, ApiWire, AuthKind, PersonalSettings, valid_text};

mod connection;
#[cfg(test)]
mod tests;

pub(super) use connection::model_profile;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    PiImport,
    PiLink,
    Workspace,
    /// tinyeditor's own `models.json`: its profiles keep the provider's ID as their name, and
    /// its `apiKey` is only a reference (`keychain:<ref>`, `env:<NAME>`).
    Tinyeditor,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PiImportReport {
    pub profiles: Vec<PiProfileSummary>,
    pub notices: Vec<PiImportNotice>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PiProfileSummary {
    pub id: String,
    pub endpoint: String,
    pub wire: ApiWire,
    pub auth: AuthKind,
    pub environment_variable: Option<String>,
    pub models: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PiImportNotice {
    pub provider: String,
    pub model_number: Option<usize>,
    pub skipped: bool,
    pub reason: &'static str,
}

impl PiImportNotice {
    pub fn description(&self) -> String {
        let model = self
            .model_number
            .map_or_else(String::new, |number| format!(" · Model {number}"));
        format!("{}{model} · {}", self.provider, self.reason)
    }
}

#[must_use]
pub struct PiImportPlan {
    profiles: BTreeMap<String, AgentProfile>,
    report: PiImportReport,
}

impl PiImportPlan {
    pub(super) fn into_profiles(self) -> BTreeMap<String, AgentProfile> {
        self.profiles
    }

    /// A confirmation identifies the exact profiles and compatibility notices reviewed.
    pub fn review_id(&self) -> String {
        let data =
            serde_json::to_vec(&(&self.profiles, &self.report)).expect("JSON profile definitions");
        hex::encode(Sha256::digest(data))
    }

    pub fn report(&self) -> &PiImportReport {
        &self.report
    }
}

impl PersonalSettings {
    /// Read a selected local file. Preview does not read environment values or contact providers.
    pub fn preview_pi_import(&self, path: &Path) -> Result<PiImportPlan> {
        let mut existing = self.config.agent.profiles.clone();
        existing.retain(|id, _| !self.is_pi_profile(id));
        plan(&read_source(path)?, &existing)
    }

    /// Preview workspace metadata without binding secrets, changing the default or contacting a host.
    pub fn preview_workspace_providers(&self, providers: &Value) -> Result<PiImportPlan> {
        project(
            providers,
            &self.config.agent.profiles,
            Source::Workspace,
            |_, _, _, _| {},
        )
    }

    /// Add all compatible profiles together. Existing profiles, the default, and grants stay intact.
    pub fn apply_pi_import(&mut self, plan: PiImportPlan) -> Result<PiImportReport> {
        if plan.profiles.is_empty() {
            return Ok(plan.report);
        }
        ensure!(
            plan.profiles
                .keys()
                .all(|id| !self.config.agent.profiles.contains_key(id) || self.is_pi_profile(id)),
            "Some of the import profiles now exist. Preview the Pi file again."
        );
        self.edit(|doc| {
            for (id, profile) in &plan.profiles {
                set_entry(doc, "agent", "profiles", id, profile)?;
            }
            Ok(())
        })?;
        Ok(plan.report)
    }
}

pub(super) fn read_source(path: &Path) -> Result<Value> {
    let metadata = std::fs::metadata(path).context("Could not open Pi models.json")?;
    ensure!(metadata.is_file(), "Select a regular Pi models.json file");
    let input = File::open(path).context("Could not open Pi models.json")?;
    ensure!(
        input.metadata()?.is_file(),
        "Select a regular Pi models.json file"
    );
    serde_json::from_reader(BufReader::new(input)).map_err(|error| {
        anyhow!(
            "Invalid Pi models.json at line {}, column {}",
            error.line(),
            error.column()
        )
    })
}

fn plan(config: &Value, existing: &BTreeMap<String, AgentProfile>) -> Result<PiImportPlan> {
    project(
        &config["providers"],
        existing,
        Source::PiImport,
        |_, _, _, _| {},
    )
}

pub(super) fn project(
    providers: &Value,
    existing: &BTreeMap<String, AgentProfile>,
    source: Source,
    mut visit: impl FnMut(&str, &str, &mut AgentProfile, &Value),
) -> Result<PiImportPlan> {
    let providers = providers
        .as_object()
        .context("Pi models.json needs a providers object")?;
    let mut result = PiImportPlan {
        profiles: BTreeMap::new(),
        report: PiImportReport {
            profiles: Vec::new(),
            notices: Vec::new(),
        },
    };
    for (provider_id, provider) in providers {
        if source == Source::Workspace
            && (provider_id.is_empty()
                || !provider_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || provider["apiKey"].as_str().is_some_and(|key| {
                    !key.is_empty()
                        && provider_id.contains(key)
                        && !(provider_id == "ollama" && key == "ollama")
                }))
        {
            notice(
                &mut result.report.notices,
                "Workspace provider",
                None,
                true,
                "Invalid or credential-bearing provider name",
            );
            continue;
        }
        let prefix = match source {
            Source::Workspace => "workspace-",
            Source::Tinyeditor => "",
            Source::PiImport | Source::PiLink => "pi-",
        };
        let base = profile_name(provider_id, prefix);
        let candidates = provider_profiles(
            provider_id,
            &base,
            provider,
            source,
            &mut result.report.notices,
        );
        for (index, mut profile) in candidates.into_iter().enumerate() {
            let id = group_name(&base, index);
            if existing.contains_key(&id) || result.profiles.contains_key(&id) {
                notice(
                    &mut result.report.notices,
                    &id,
                    None,
                    true,
                    "Profile name already exists",
                );
                continue;
            }
            if !matches!(source, Source::PiLink | Source::Tinyeditor) {
                result.report.profiles.push(PiProfileSummary {
                    id: id.clone(),
                    endpoint: profile
                        .base_url
                        .clone()
                        .expect("Pi profiles have an endpoint"),
                    wire: profile.wire.expect("Pi profiles have a wire"),
                    auth: profile.auth,
                    environment_variable: profile.api_key_env.clone(),
                    models: profile.models.clone(),
                });
            }
            visit(&id, provider_id, &mut profile, provider);
            result.profiles.insert(id, profile);
        }
    }
    Ok(result)
}

fn provider_profiles(
    provider_id: &str,
    label: &str,
    provider: &Value,
    source: Source,
    notices: &mut Vec<PiImportNotice>,
) -> Vec<AgentProfile> {
    let Some(models) = provider["models"]
        .as_array()
        .filter(|models| !models.is_empty())
    else {
        notice(
            notices,
            label,
            None,
            true,
            "No explicit models. Pi built-in and extension catalogs are not imported.",
        );
        return Vec::new();
    };
    if present(&provider["oauth"]) || present(&provider["headers"]) {
        notice(
            notices,
            label,
            None,
            true,
            "Provider uses OAuth or custom request headers",
        );
        return Vec::new();
    }
    let uses_metadata = provider.as_object().is_some_and(|provider| {
        provider.keys().any(|key| {
            !matches!(
                key.as_str(),
                "models" | "api" | "baseUrl" | "apiKey" | "headers" | "oauth" | "authHeader"
            )
        })
    }) || models.iter().any(|model| {
        model.as_object().is_some_and(|model| {
            model
                .keys()
                .any(|key| !matches!(key.as_str(), "id" | "api" | "baseUrl" | "headers"))
        })
    });
    if uses_metadata {
        notice(
            notices,
            label,
            None,
            false,
            "Pi metadata and request overrides are not carried over",
        );
    }
    let mut profiles = Vec::new();
    let mut model_ids = BTreeSet::new();
    for (index, model) in models.iter().enumerate() {
        let number = Some(index + 1);
        let Some(model_id) = model["id"].as_str().filter(|id| valid_text(id)) else {
            notice(notices, label, number, true, "Missing or invalid model ID");
            continue;
        };
        if !model_ids.insert(model_id) {
            notice(notices, label, number, true, "Duplicate model ID");
            continue;
        }
        match model_profile(provider_id, provider, model, source) {
            Ok((profile, credential_note)) => {
                if let Some(reason) = credential_note {
                    notice(notices, label, number, false, reason);
                }
                if source != Source::PiLink && profile.adaptive_thinking {
                    notice(
                        notices,
                        label,
                        number,
                        false,
                        "TinyEditor requests adaptive thinking by default for this model",
                    );
                }
                add_model(&mut profiles, profile, model_id);
            }
            Err(reason) => notice(notices, label, number, true, reason),
        }
    }
    profiles
}

fn present(value: &Value) -> bool {
    !value.is_null() && !value.as_object().is_some_and(serde_json::Map::is_empty)
}

fn add_model(profiles: &mut Vec<AgentProfile>, mut profile: AgentProfile, model: &str) {
    if let Some(group) = profiles.iter_mut().find(|group| {
        group.base_url == profile.base_url
            && group.wire == profile.wire
            && group.adaptive_thinking == profile.adaptive_thinking
            && group.auth == profile.auth
            && group.api_key_env == profile.api_key_env
    }) {
        group.models.push(model.to_owned());
    } else {
        profile.default_model = Some(model.to_owned());
        profile.models.push(model.to_owned());
        profiles.push(profile);
    }
}

fn profile_name(provider: &str, prefix: &str) -> String {
    let suffix = provider
        .bytes()
        .take(32 - prefix.len())
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') {
                char::from(byte)
            } else {
                '-'
            }
        })
        .collect::<String>();
    format!("{prefix}{suffix}")
}

fn group_name(base: &str, index: usize) -> String {
    if index == 0 {
        return base.to_owned();
    }
    let suffix = format!("-{}", index + 1);
    format!("{}{suffix}", &base[..base.len().min(32 - suffix.len())])
}

fn notice(
    notices: &mut Vec<PiImportNotice>,
    provider: &str,
    model_number: Option<usize>,
    skipped: bool,
    reason: &'static str,
) {
    notices.push(PiImportNotice {
        provider: provider.to_owned(),
        model_number,
        skipped,
        reason,
    });
}
