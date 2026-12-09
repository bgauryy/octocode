//! Personal settings writes, local vault access and explicit executable probes run off the UI thread.
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, ensure};
use tiny_core::config::{AgentProfile, McpServerSpec, PersonalSettings, PiImportPlan};

use super::pi_import::Outcome;

pub(super) enum Change {
    Reload,
    WorkspaceMcp(PathBuf),
    PreviewWorkspace(PathBuf),
    ImportWorkspace(PathBuf, String),
    PiSource(tiny_core::config::PiModelsSource),
    DefaultProfile(String),
    PickPi(PathBuf),
    PreviewPi(PathBuf),
    ImportPi(PiImportPlan),
    Profile(String, AgentProfile, bool, bool),
    Server(String, McpServerSpec, bool),
    RemoveProfile(String),
    RemoveServer(String),
    ServerEnv(String, String, Option<String>),
    TestServer(String, McpServerSpec),
    Discover(String, AgentProfile),
    TestPrompt(String, AgentProfile),
    Version(String),
    State(String, bool),
    Secret(String, bool, Option<String>),
    /// A command's shortcut: the chord for `[keys]` (`None`: back to the default), and
    /// what to say once it is saved.
    Shortcut(String, Option<String>, String),
}

pub(super) struct Reply {
    pub settings: Option<PersonalSettings>,
    pub status: String,
    pub close_form: bool,
    pub models: Vec<String>,
    pub pi_import: Option<Outcome>,
}

impl Change {
    fn closes_form(&self) -> bool {
        !matches!(
            self,
            Self::Version(_)
                | Self::PickPi(_)
                | Self::PreviewPi(_)
                | Self::PreviewWorkspace(_)
                | Self::WorkspaceMcp(_)
                | Self::State(..)
                | Self::TestServer(..)
                | Self::Discover(..)
                | Self::TestPrompt(..)
        )
    }

    pub(super) fn run(self, home: &Path, mut settings: Option<PersonalSettings>) -> Reply {
        let close_form = self.closes_form();
        let mut models = Vec::new();
        let mut pi_import = None;
        let result = match self {
            Self::PreviewWorkspace(root) => settings
                .as_ref()
                .ok_or_else(|| anyhow!("Reload personal settings first"))
                .and_then(|snapshot| {
                    tiny_core::agent::workspace_providers::preview(snapshot, &root)
                })
                .map(|plan| {
                    pi_import = Some(Outcome::Preview(plan));
                    String::new()
                }),
            Self::ImportWorkspace(root, reviewed) => settings
                .as_mut()
                .ok_or_else(|| anyhow!("Reload personal settings first"))
                .and_then(|snapshot| {
                    tiny_core::agent::workspace_providers::import(snapshot, &root, &reviewed)
                })
                .map(|report| {
                    let count = report.profiles.len();
                    pi_import = Some(Outcome::Imported(report));
                    format!("Imported {count} personal provider profiles")
                }),
            Self::PickPi(path) => {
                let dir = path.ancestors().find(|dir| dir.is_dir()).unwrap_or(home);
                pi_import = crate::shell::dialog_os::run_platform_picker(
                    crate::app::workspace::PathPurpose::OpenFileOrFolder,
                    dir,
                    None,
                )
                .map(Outcome::Picked);
                Ok(String::new())
            }
            Self::PreviewPi(path) => settings
                .as_ref()
                .ok_or_else(|| anyhow!("Reload personal settings first"))
                .and_then(|settings| settings.preview_pi_import(&path))
                .map(|plan| {
                    pi_import = Some(Outcome::Preview(plan));
                    String::new()
                }),
            Self::ImportPi(plan) => settings
                .as_mut()
                .ok_or_else(|| anyhow!("Reload personal settings first"))
                .and_then(|settings| settings.apply_pi_import(plan))
                .map(|report| {
                    let status = format!("Imported {} Pi profiles", report.profiles.len());
                    pi_import = Some(Outcome::Imported(report));
                    status
                }),
            Self::TestServer(id, spec) => super::probe::server(home, &id, &spec),
            Self::Discover(id, spec) => model_request(home, &id, &spec, false).map(|catalog| {
                if settings
                    .as_ref()
                    .is_some_and(|settings| settings.is_pi_profile(&id))
                {
                    return format!("Advertised models · {}", catalog.join(", "));
                }
                models = catalog;
                format!(
                    "Discovered {} models. Save to keep these IDs.",
                    models.len()
                )
            }),
            Self::TestPrompt(id, spec) => model_request(home, &id, &spec, true).map(|_| {
                format!(
                    "Test prompt succeeded for {id} · {}",
                    spec.default_model.as_deref().unwrap_or_default()
                )
            }),

            Self::Reload => PersonalSettings::load(home).map(|snapshot| {
                settings = Some(snapshot);
                String::new()
            }),
            Self::Version(program) => tiny_core::lsp::detect::installed_version(&program, home)
                .map(|(path, version)| format!("{} · {version}", path.display()))
                .ok_or_else(|| {
                    anyhow!("Could not read --version from {program} within five seconds")
                }),
            _ => settings
                .as_mut()
                .ok_or_else(|| anyhow!("Reload personal settings first"))
                .and_then(|snapshot| self.apply(snapshot)),
        };
        Reply {
            models,
            settings,
            close_form: close_form && result.is_ok(),
            status: result.unwrap_or_else(|err| format!("{err:#}")),
            pi_import,
        }
    }

    fn apply(self, settings: &mut PersonalSettings) -> Result<String> {
        match self {
            Self::WorkspaceMcp(root) => {
                let catalog = tiny_core::agent::workspace_mcp::inspect(&root)?;
                let mut rows: Vec<_> = catalog
                    .servers
                    .into_iter()
                    .map(|server| server.id)
                    .collect();
                rows.extend(catalog.notices);
                return Ok(if rows.is_empty() {
                    "No workspace MCP servers declared.".into()
                } else {
                    rows.join("\n")
                });
            }
            Self::PiSource(source) => {
                settings.set_pi_models(&source)?;
                return Ok(settings
                    .pi_source_error
                    .clone()
                    .unwrap_or_else(|| "Pi model source saved".into()));
            }
            Self::Shortcut(command, chord, saved) => {
                settings.set_shortcut(&command, chord.as_deref())?;
                return Ok(saved);
            }
            Self::DefaultProfile(id) => settings.set_default_profile(&id)?,
            Self::Profile(id, spec, default, new) => {
                ensure!(
                    !new || !settings.config.agent.profiles.contains_key(&id),
                    "A profile named {id} already exists"
                );
                settings.save_profile(&id, &spec, default)?;
            }
            Self::Server(id, spec, new) => {
                ensure!(
                    !new || !settings.config.mcp.servers.contains_key(&id),
                    "An MCP server named {id} already exists"
                );
                settings.save_server(&id, &spec)?;
            }
            Self::RemoveProfile(id) => {
                settings.remove_profile(&id)?;
            }
            Self::RemoveServer(id) => {
                settings.remove_server(&id)?;
            }
            Self::ServerEnv(id, var, secret) => match secret {
                Some(value) => settings.rotate_server_env_secret(&id, &var, &value)?,
                None => settings.remove_server_env_secret(&id, &var)?,
            },
            Self::State(id, server) => {
                let state = if server {
                    settings.server_credential_state(&id)
                } else {
                    settings.profile_credential_state(&id)
                };
                return Ok(format!("Credential state · {state:?}"));
            }
            Self::Secret(id, server, secret) => match (server, secret) {
                (true, Some(value)) => settings.rotate_server_secret(&id, &value)?,
                (false, Some(value)) => settings.rotate_profile_secret(&id, &value)?,
                (true, None) => settings.remove_server_secret(&id)?,
                (false, None) => settings.remove_profile_secret(&id)?,
            },
            Self::PreviewWorkspace(..)
            | Self::ImportWorkspace(..)
            | Self::TestServer(..)
            | Self::Discover(..)
            | Self::TestPrompt(..)
            | Self::Version(_)
            | Self::PickPi(_)
            | Self::PreviewPi(_)
            | Self::ImportPi(_)
            | Self::Reload => {
                anyhow::bail!("This action requires a settings location")
            }
        }
        Ok("Personal settings saved".into())
    }
}

fn model_request(home: &Path, id: &str, spec: &AgentProfile, prompt: bool) -> Result<Vec<String>> {
    use tiny_core::agent::direct::{self, Message, Request};
    let settings = PersonalSettings::load(home)?;
    let secret = settings.resolve_profile_secret(id, spec)?;
    let base = spec
        .base_url
        .as_deref()
        .ok_or_else(|| anyhow!("Configure a base URL first"))?;
    let wire = tiny_core::agent::connect_cli::api_wire(spec)?;
    if !prompt {
        return direct::discover_models(wire, base, secret.as_deref());
    }
    let request = Request {
        options: direct::TurnOptions::default(),
        wire,
        base_url: base.to_owned(),
        model: spec
            .default_model
            .clone()
            .ok_or_else(|| anyhow!("Configure a default model first"))?,
        secret,
        messages: vec![Message::User("Reply with OK.".into())],
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let _turn = direct::start(request, move |result| {
        let _ = tx.send(result);
    })?;
    rx.recv()
        .map_err(|_| anyhow!("Test prompt worker stopped"))??;
    Ok(Vec::new())
}
