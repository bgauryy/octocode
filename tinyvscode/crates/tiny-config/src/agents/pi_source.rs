//! Project the selected personal Pi file into the agent catalog without importing it.
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{AuthKind, PersonalSettings, pi_import};
use crate::Config;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PiModelsSource {
    pub enabled: bool,
    pub path: Option<PathBuf>,
}

impl Default for PiModelsSource {
    fn default() -> Self {
        Self {
            enabled: true,
            path: None,
        }
    }
}

impl PiModelsSource {
    /// Never resolve a relative config path against the current workspace.
    pub fn resolved_path(&self) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        if let Some(path) = &self.path {
            return absolute_personal_path(path);
        }
        if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR").filter(|dir| !dir.is_empty()) {
            return absolute_personal_path(Path::new(&dir)).map(|dir| dir.join("models.json"));
        }
        std::env::home_dir().map(|dir| dir.join(".pi/agent/models.json"))
    }
}

fn absolute_personal_path(path: &Path) -> Option<PathBuf> {
    if let Ok(rest) = path.strip_prefix("~") {
        return std::env::home_dir().map(|home| home.join(rest));
    }
    path.is_absolute().then(|| path.to_owned())
}

#[derive(Default)]
pub(crate) struct Projection {
    pub key: Option<String>,
    pub error: Option<String>,
}

impl Projection {
    pub(crate) fn apply(config: &mut Config, requested_id: Option<&str>) -> Self {
        let mut result = Self::default();
        let source = &config.agent.pi_models;
        if let Some(path) = source.resolved_path() {
            let loaded = pi_import::read_source(&path).and_then(|data| {
                pi_import::project(
                    &data["providers"],
                    &config.agent.profiles,
                    pi_import::Source::PiLink,
                    |id, provider_id, profile, provider| {
                        let mut binding = Sha256::new();
                        binding.update(path.as_os_str().as_encoded_bytes());
                        binding.update([0]);
                        binding.update(provider_id.as_bytes());
                        profile.pi_source_id = Some(hex::encode(binding.finalize()));
                        if requested_id == Some(id) && profile.auth == AuthKind::PiFile {
                            // The projection has already checked the dialect, TLS, credential
                            // syntax and the destination against the provider's declared origin.
                            result.key = provider["apiKey"].as_str().map(str::to_owned);
                        }
                    },
                )
            });
            match loaded {
                Ok(plan) => config.agent.profiles.extend(plan.into_profiles()),
                Err(err) => {
                    let missing = err
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == ErrorKind::NotFound);
                    if source.path.is_some() || !missing {
                        result.error = Some(format!("{err:#}"));
                    }
                }
            }
        } else if source.enabled {
            result.error = Some("Pi models path must be absolute or start with ~/".into());
        }
        if config
            .agent
            .default_profile
            .as_ref()
            .is_some_and(|id| !config.agent.profiles.contains_key(id))
        {
            config.agent.default_profile = None;
        }
        result
    }
}

impl PersonalSettings {
    pub fn is_pi_profile(&self, id: &str) -> bool {
        self.config
            .agent
            .profiles
            .get(id)
            .is_some_and(|profile| profile.pi_source_id.is_some())
    }

    pub fn set_pi_models(&mut self, source: &PiModelsSource) -> Result<()> {
        if let Some(path) = &source.path {
            ensure!(
                absolute_personal_path(path).is_some(),
                "Pi models path must be absolute or start with ~/"
            );
        }
        self.edit(|doc| {
            let agent = super::settings::ensure_table(doc.as_table_mut(), "agent")?;
            if !source.enabled
                && agent
                    .get("default_profile")
                    .and_then(toml_edit::Item::as_str)
                    .is_some_and(|id| {
                        id.starts_with("pi-")
                            && !agent
                                .get("profiles")
                                .and_then(toml_edit::Item::as_table_like)
                                .is_some_and(|profiles| profiles.contains_key(id))
                    })
            {
                agent.remove("default_profile");
            }
            let dest = super::settings::ensure_table(agent, "pi_models")?;
            dest.insert("enabled", toml_edit::value(source.enabled));
            if let Some(path) = &source.path {
                let path = path
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("Pi models path must be valid Unicode"))?;
                dest.insert("path", toml_edit::value(path));
            } else {
                dest.remove("path");
            }
            Ok(())
        })
    }

    pub fn set_default_profile(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.config.agent.profiles.contains_key(id),
            "Unknown profile"
        );
        self.edit(|doc| {
            super::settings::ensure_table(doc.as_table_mut(), "agent")?
                .insert("default_profile", toml_edit::value(id));
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
