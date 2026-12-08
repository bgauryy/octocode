//! Personal settings writes, local vault access and explicit executable probes run off the UI thread.
use std::path::Path;

use anyhow::{Result, anyhow, ensure};
use tiny_config::{AgentProfile, McpServerSpec, PersonalSettings};

pub(super) enum Change {
    Reload,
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
}

pub(super) struct Reply {
    pub settings: Option<PersonalSettings>,
    pub status: String,
    pub close_form: bool,
    pub models: Vec<String>,
}

impl Change {
    pub(super) fn run(self, home: &Path, mut settings: Option<PersonalSettings>) -> Reply {
        let close_form = !matches!(
            self,
            Self::Version(_)
                | Self::State(..)
                | Self::TestServer(..)
                | Self::Discover(..)
                | Self::TestPrompt(..)
        );
        let mut models = Vec::new();
        let result = match self {
            Self::TestServer(id, spec) => super::probe::server(home, &id, &spec),
            Self::Discover(id, spec) => model_request(home, &id, &spec, false).map(|catalog| {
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
            Self::Version(program) => tiny_lsp::detect::installed_version(&program, home)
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
        }
    }

    fn apply(self, settings: &mut PersonalSettings) -> Result<String> {
        match self {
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
            Self::TestServer(..)
            | Self::Discover(..)
            | Self::TestPrompt(..)
            | Self::Version(_)
            | Self::Reload => {
                anyhow::bail!("This action requires a settings location")
            }
        }
        Ok("Personal settings saved".into())
    }
}

fn model_request(home: &Path, id: &str, spec: &AgentProfile, prompt: bool) -> Result<Vec<String>> {
    use tiny_agent::direct::{self, Message, Request, Wire};
    use tiny_config::ApiWire;
    let settings = PersonalSettings::load(home)?;
    let secret = settings.resolve_profile_secret(id, spec)?;
    let base = spec
        .base_url
        .as_deref()
        .ok_or_else(|| anyhow!("Configure a base URL first"))?;
    let wire = match spec
        .wire
        .ok_or_else(|| anyhow!("Configure an API dialect first"))?
    {
        ApiWire::OpenAiChat => Wire::OpenAiChat,
        ApiWire::AnthropicMessages => Wire::AnthropicMessages,
        ApiWire::GeminiGenerateContent => Wire::GeminiGenerateContent,
    };
    if !prompt {
        return direct::discover_models(wire, base, secret.as_deref());
    }
    let request = Request {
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
