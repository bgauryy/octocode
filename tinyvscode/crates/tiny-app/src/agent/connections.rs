//! Binding a named agent to its personal configuration, workspace and running session.
use super::acp::{AcpSession, DEFAULT_AGENT_COMMAND};
use crate::app::App;
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use tiny_agent::acp::{AcpEvent, ExternalMcpServer};
use tiny_config::{AgentKind, AgentProfile, AgentProtocol, Config, McpServerSpec};

pub(super) enum Launch {
    Terminal(String, Vec<String>),
    Structured {
        program: String,
        args: Option<Vec<String>>,
        pass_env: Vec<String>,
    },
}

#[derive(Default)]
pub(crate) struct Connections {
    active: Option<String>,
    selection: Option<String>,
    configured_default: Option<String>,
    inactive: HashMap<String, (AcpSession, Option<u64>)>,
    generation: u64,
}

impl Connections {
    pub(super) fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.generation
    }

    pub(crate) fn session_for<'a>(
        &'a mut self,
        current: &'a mut AcpSession,
        generation: u64,
    ) -> Option<&'a mut AcpSession> {
        if current.connection_id == generation {
            return Some(current);
        }
        self.inactive
            .values_mut()
            .map(|(session, _)| session)
            .find(|session| session.connection_id == generation)
    }
}

// Tokens in legacy MCP env maps are never embedded in argv, session database keys, or logs.
pub(crate) fn revision(spec: &impl serde::Serialize) -> String {
    let data = serde_json::to_vec(spec).expect("configuration records have string keys");
    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            write!(&mut hex, "{b:02x}").expect("string write");
            hex
        })
}

fn profile_key(config: &Config, name: Option<&str>) -> Option<String> {
    let digest = match name {
        Some(id) => {
            let p = config.agent.profiles.get(id)?;
            let grants: Vec<_> = p
                .mcp_servers
                .iter()
                .map(|name| (name, config.mcp.servers.get(name)))
                .collect();
            revision(&(id, p, grants))
        }
        None => revision(&(
            &config.agent.command,
            config.agent.protocol == AgentProtocol::Acp,
            &config.mcp,
        )),
    };
    Some(digest)
}

impl super::Agent {
    /// Switch profiles without starting a process or sending the text in the composer.
    pub(crate) fn sync_profile(&mut self, config: &Config) {
        if self.connections.configured_default != config.agent.default_profile {
            self.connections
                .configured_default
                .clone_from(&config.agent.default_profile);
            self.connections.selection = None;
        }
        if self
            .connections
            .selection
            .as_ref()
            .is_some_and(|id| !config.agent.profiles.contains_key(id))
        {
            self.connections.selection = None;
        }
        let wanted = profile_key(
            config,
            self.connections
                .selection
                .as_deref()
                .or(config.agent.default_profile.as_deref()),
        );
        let active = &mut self.connections.active;
        let mut valid = std::collections::HashSet::new();
        valid.extend(profile_key(config, None));
        valid.extend(
            config
                .agent
                .profiles
                .keys()
                .filter_map(|id| profile_key(config, Some(id))),
        );
        self.connections.inactive.retain(|k, _| valid.contains(k));
        if *active == wanted {
            return;
        }
        let old = std::mem::take(&mut self.acp);
        let terminal = self.terminal_id.take();
        if let Some(key) = active.take().filter(|k| valid.contains(k)) {
            self.connections.inactive.insert(key, (old, terminal));
        }
        if let Some(previous) = wanted
            .as_ref()
            .and_then(|k| self.connections.inactive.remove(k))
        {
            (self.acp, self.terminal_id) = previous;
        }
        *active = wanted;
    }
}

impl App {
    pub(crate) fn sync_agent_profile(&mut self) {
        self.agent.sync_profile(&self.config);
    }

    pub(crate) fn route_acp_event(&mut self, generation: u64, event: AcpEvent) {
        if self.agent.acp.connection_id == generation {
            self.on_acp_event(event);
        } else if let Some(session) = self
            .agent
            .connections
            .session_for(&mut self.agent.acp, generation)
        {
            session.pending_events.push_back(event);
        }
    }

    pub(super) fn agent_session_key(&self) -> String {
        format!(
            "agent.session.v2:{}:{}",
            self.agent
                .connections
                .active
                .as_deref()
                .unwrap_or("unbound"),
            self.root.display()
        )
    }

    pub(crate) fn current_profile_name(&self) -> Option<&str> {
        self.agent
            .connections
            .selection
            .as_deref()
            .or(self.config.agent.default_profile.as_deref())
    }

    pub(crate) fn profile_picker(&mut self, ui: &mut egui::Ui) {
        if self.config.agent.profiles.is_empty() {
            return;
        }
        let label = self
            .current_profile_name()
            .unwrap_or("Default agent")
            .to_owned();
        let mut selected = None;
        let picker = egui::ComboBox::from_id_salt("active-agent-profile")
            .selected_text(label.as_str())
            .show_ui(ui, |ui| {
                for name in self.config.agent.profiles.keys() {
                    let item = ui.selectable_label(name == &label, name);
                    crate::shell::smoke::publish_button(
                        ui.ctx(),
                        &format!("profile:{name}"),
                        item.rect,
                    );
                    if item.clicked() {
                        selected = Some(name.clone());
                    }
                }
            });
        crate::shell::smoke::publish_button(ui.ctx(), "Chat profile", picker.response.rect);
        if let Some(id) = selected {
            self.select_agent_profile(id);
            self.agent.tab = if self.structured_profile_selected() {
                super::AgentTab::Chat
            } else {
                super::AgentTab::Activity
            };
        }
    }

    pub(crate) fn select_agent_profile(&mut self, id: String) {
        self.agent.connections.selection = Some(id);
        self.sync_agent_profile();
    }

    pub(crate) fn structured_profile_selected(&self) -> bool {
        match self.current_profile_name() {
            Some(id) => self
                .config
                .agent
                .profiles
                .get(id)
                .is_some_and(|p| p.kind != AgentKind::Terminal),
            None => self.config.agent.protocol == AgentProtocol::Acp,
        }
    }

    pub(super) fn agent_launch(&self) -> Result<Launch> {
        let cfg = &self.config.agent;
        if let Some(id) = self.current_profile_name() {
            let profile = cfg
                .profiles
                .get(id)
                .context("Selected agent profile is missing")?;
            return named_launch(&self.home, id, profile);
        }
        let command = cfg
            .command
            .as_deref()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(DEFAULT_AGENT_COMMAND);
        if cfg.protocol == AgentProtocol::Acp {
            return Ok(Launch::Structured {
                program: command.into(),
                args: None,
                pass_env: Vec::new(),
            });
        }
        let mut words = tiny_lsp::split_command(command)?.into_iter();
        Ok(Launch::Terminal(
            words.next().context("Empty agent command")?,
            words.collect(),
        ))
    }

    pub(super) fn managed_mcp_servers(&mut self) -> Result<Vec<ExternalMcpServer>> {
        let exe = std::env::current_exe()?;
        let selected = self.current_profile_name().map(str::to_owned);
        let profile = selected
            .as_ref()
            .and_then(|id| self.config.agent.profiles.get(id));
        let mut servers = Vec::new();
        for (id, spec) in &self.config.mcp.servers {
            if !granted(profile, id, spec) {
                continue;
            }
            let mut connector = server_connector(&exe, &self.home, id, spec);
            if spec.transport == tiny_config::McpTransport::StreamableHttp
                && spec.auth == tiny_config::AuthKind::Env
            {
                use std::collections::hash_map::Entry;
                let relay = match self.agent.acp.relays.entry(id.clone()) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => e.insert(super::mcp_relay::Relay::start(
                        &self.home,
                        id.clone(),
                        spec.clone(),
                    )?),
                };
                connector.env.push((
                    "TINYEDITOR_MCP_RELAY".into(),
                    relay.endpoint.to_string_lossy().into_owned(),
                ));
            }
            servers.push(connector);
        }
        Ok(servers)
    }
}

fn named_launch(home: &Path, id: &str, profile: &AgentProfile) -> Result<Launch> {
    if matches!(profile.kind, AgentKind::Api | AgentKind::Codex) {
        return Ok(Launch::Structured {
            program: std::env::current_exe()?.to_string_lossy().into_owned(),
            args: Some(vec![
                "--agent-api".into(),
                id.into(),
                revision(profile),
                home.to_string_lossy().into_owned(),
            ]),
            pass_env: profile.api_key_env.iter().cloned().collect(),
        });
    }
    let Some(program) = profile.program.clone() else {
        bail!("CLI profile requires an executable")
    };
    Ok(if profile.kind == AgentKind::Terminal {
        Launch::Terminal(
            std::env::current_exe()?.to_string_lossy().into_owned(),
            vec![
                "--agent-terminal".into(),
                id.into(),
                revision(profile),
                home.to_string_lossy().into_owned(),
            ],
        )
    } else {
        Launch::Structured {
            program,
            args: Some(profile.args.clone()),
            pass_env: Vec::new(),
        }
    })
}

pub(super) fn relay_environment(servers: &[ExternalMcpServer]) -> Vec<(String, String)> {
    let relays: std::collections::BTreeMap<_, _> = servers
        .iter()
        .filter_map(|server| {
            server
                .env
                .iter()
                .find(|(name, _)| name == "TINYEDITOR_MCP_RELAY")
                .map(|(_, v)| (&server.name, v))
        })
        .collect();
    if relays.is_empty() {
        return Vec::new();
    }
    vec![(
        "TINYEDITOR_MCP_RELAYS".into(),
        serde_json::to_string(&relays).expect("string map"),
    )]
}

pub(super) fn granted(profile: Option<&AgentProfile>, id: &str, spec: &McpServerSpec) -> bool {
    id != "tinyeditor"
        && spec.enabled.unwrap_or(true)
        && profile
            .is_none_or(|p| spec.enabled == Some(true) && p.mcp_servers.iter().any(|s| s == id))
}

pub(super) fn server_connector(
    exe: &Path,
    home: &Path,
    id: &str,
    spec: &McpServerSpec,
) -> ExternalMcpServer {
    ExternalMcpServer {
        name: id.to_owned(),
        command: exe.to_string_lossy().into_owned(),
        args: vec![
            "--mcp-server".into(),
            id.to_owned(),
            revision(spec),
            home.to_string_lossy().into_owned(),
        ],
        env: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
