//! Project the selected personal Pi file into the agent catalog without importing it.
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::{AuthKind, CatalogSource, PersonalSettings, pi_import};
use crate::Config;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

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
        let (pi_dir, home) = personal_folders();
        self.resolve(pi_dir, home)
    }

    /// [`Self::resolved_path`] with Pi's `PI_CODING_AGENT_DIR` and the home folder given.
    pub fn resolve(&self, pi_dir: Option<OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        if let Some(path) = &self.path {
            return absolute_personal_path(path, home.as_deref());
        }
        if let Some(dir) = pi_dir.filter(|dir| !dir.is_empty()) {
            return absolute_personal_path(Path::new(&dir), home.as_deref())
                .map(|dir| dir.join("models.json"));
        }
        home.map(|dir| dir.join(".pi/agent/models.json"))
    }
}

/// Pi's `PI_CODING_AGENT_DIR` and the home folder of the person running the editor.
#[cfg(not(test))]
pub(crate) fn personal_folders() -> (Option<OsString>, Option<PathBuf>) {
    (
        std::env::var_os("PI_CODING_AGENT_DIR"),
        std::env::home_dir(),
    )
}

/// Unit tests stand for a machine without Pi, so none reads this machine's
/// `~/.pi/agent/models.json`; [`PiModelsSource::resolve`] tests the lookup itself.
#[cfg(test)]
pub(crate) fn personal_folders() -> (Option<OsString>, Option<PathBuf>) {
    (
        None,
        Some(PathBuf::from("/nonexistent-tinyeditor-test-home")),
    )
}

/// What the linked Pi file added to the catalog, for Settings to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PiSourceStatus {
    /// The file the source reads; `None` while the source is off or its path is not absolute.
    pub path: Option<PathBuf>,
    /// The file exists and parsed.
    pub found: bool,
    /// Providers the file declares.
    pub providers: usize,
    /// Model IDs linked into the catalog.
    pub models: usize,
    /// Providers and models left out; a preview of the file lists why.
    pub skipped: usize,
    /// Provider IDs an earlier catalog (tinyeditor's own `models.json`) already declares.
    pub shadowed: Vec<String>,
}

fn absolute_personal_path(path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    if let Ok(rest) = path.strip_prefix("~") {
        return home.map(|home| home.join(rest));
    }
    path.is_absolute().then(|| path.to_owned())
}

#[derive(Default)]
pub(crate) struct Projection {
    pub key: Option<String>,
    pub error: Option<String>,
    pub status: PiSourceStatus,
    /// What tinyeditor's own `models.json` linked, and why it could not.
    pub own: PiSourceStatus,
    pub own_error: Option<String>,
}

impl Projection {
    /// Links tinyeditor's `<home>/models.json`, then the Pi source, into `config`.
    pub(crate) fn apply(config: &mut Config, home: &Path, requested_id: Option<&str>) -> Self {
        let path = config.agent.pi_models.resolved_path();
        Self::apply_linked(config, Some(home), requested_id, path)
    }

    /// Link the profiles of the Pi file at `path`, the source's resolved location.
    #[cfg(test)]
    pub(crate) fn apply_at(
        config: &mut Config,
        requested_id: Option<&str>,
        path: Option<PathBuf>,
    ) -> Self {
        Self::apply_linked(config, None, requested_id, path)
    }

    /// Links tinyeditor's file in `home` (when given) and then the Pi file at `path`; a Pi
    /// provider whose ID tinyeditor's file declares is left out and listed as shadowed.
    pub(crate) fn apply_linked(
        config: &mut Config,
        home: Option<&Path>,
        requested_id: Option<&str>,
        path: Option<PathBuf>,
    ) -> Self {
        // A Pi source pointed at tinyeditor's own file keeps reading it as a Pi file, as it
        // did before tinyeditor had one; the file is linked once.
        let own = home
            .filter(|home| {
                !path.as_deref().is_some_and(|path| {
                    super::catalog::same_file(path, &home.join(super::catalog::FILE))
                })
            })
            .map(|home| super::catalog::link_own(config, home));
        let mut result = Self::default();
        let shadow = own.as_ref().map(|own| &own.providers);
        let source = &config.agent.pi_models;
        let tag = if source.path.is_some() {
            CatalogSource::File
        } else {
            CatalogSource::Pi
        };
        if let Some(path) = path {
            let mut providers = 0;
            let mut shadowed = Vec::new();
            let loaded = pi_import::read_source(&path).and_then(|mut data| {
                if let Some(declared) = data["providers"].as_object_mut() {
                    providers = declared.len();
                    declared.retain(|id, _| {
                        let first = !shadow.is_some_and(|ids| ids.contains(id));
                        if !first {
                            shadowed.push(id.clone());
                        }
                        first
                    });
                }
                pi_import::project(
                    &data["providers"],
                    &config.agent.profiles,
                    pi_import::Source::PiLink,
                    |id, provider_id, profile, provider| {
                        super::catalog::link(&path, tag, provider_id, profile, provider);
                        if requested_id == Some(id) && profile.auth == AuthKind::PiFile {
                            // The projection has already checked the dialect, TLS, credential
                            // syntax and the destination against the provider's declared origin.
                            result.key = provider["apiKey"].as_str().map(str::to_owned);
                        }
                    },
                )
            });
            result.status.path = Some(path);
            match loaded {
                Ok(plan) => {
                    let skipped = plan.report().notices.iter().filter(|n| n.skipped).count();
                    let profiles = plan.into_profiles();
                    result.status = PiSourceStatus {
                        found: true,
                        providers,
                        models: profiles.values().map(|profile| profile.models.len()).sum(),
                        skipped,
                        shadowed,
                        path: result.status.path.take(),
                    };
                    config.agent.profiles.extend(profiles);
                }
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
        if let Some(own) = own {
            result.own = own.status;
            result.own_error = own.error;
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
                absolute_personal_path(path, personal_folders().1.as_deref()).is_some(),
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
