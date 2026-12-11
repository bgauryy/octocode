//! Binding a named agent to its personal configuration, workspace and running session.
use super::acp::{AcpSession, DEFAULT_AGENT_COMMAND};
use crate::app::App;
use anyhow::{Context, Result};
use std::collections::HashMap;
use tiny_core::agent::acp::{AcpEvent, ExternalMcpServer};
pub(crate) use tiny_core::agent::launch::{
    Launch, granted, named_launch, relay_environment, revision, server_connector,
};
#[cfg(test)]
use tiny_core::config::AgentProfile;
use tiny_core::config::{AgentKind, AgentProtocol, Config};

mod background;
mod chats;
mod live;
pub(in crate::agent) use live::LiveChat;
mod picker;
mod session_ops;
mod split;

#[derive(Default)]
pub(crate) struct Connections {
    active: Option<String>,
    selection: Option<String>,
    configured_default: Option<String>,
    inactive: HashMap<String, (AcpSession, Option<u64>)>,
    docked: HashMap<String, AcpSession>,
    parked_chats: HashMap<(String, u64), AcpSession>,
    processing_parked_chat: bool,
    generation: u64,
    dock: Option<split::DockBinding>,
    drawing_dock: bool,
    /// A profile that is not on show is applying its events; the selection stays put.
    background: Option<background::Background>,
}

impl Connections {
    pub(crate) fn busy(&self, current: &AcpSession) -> bool {
        std::iter::once(current)
            .chain(self.inactive.values().map(|(session, _)| session))
            .chain(self.docked.values())
            .chain(self.parked_chats.values())
            .any(|session| {
                session.phase != super::AcpPhase::Idle
                    || session
                        .worktree_slots
                        .iter()
                        .any(|slot| slot.phase != super::AcpPhase::Idle)
            })
    }

    pub(super) fn remove_reviews(&mut self, client: &str) {
        for acp in self
            .inactive
            .values_mut()
            .map(|(session, _)| session)
            .chain(self.docked.values_mut())
            .chain(self.parked_chats.values_mut())
        {
            acp.reviews.remove_client(client);
            for slot in &mut acp.worktree_slots {
                slot.reviews.remove_client(client);
            }
        }
    }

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
            .chain(self.docked.values_mut())
            .chain(self.parked_chats.values_mut())
            .find(|session| session.connection_id == generation)
    }
}

/// The store namespace of the chats bound to profile `key` in folder `root`.
fn history_key(key: Option<&str>, root: &std::path::Path) -> String {
    format!(
        "agent.session.v2:{}:{}",
        key.unwrap_or("unbound"),
        root.display()
    )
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
        if self.connections.drawing_dock || self.connections.background.is_some() {
            return;
        }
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
        self.connections.docked.retain(|k, _| valid.contains(k));
        self.connections.parked_chats.retain(|(namespace, _), _| {
            valid
                .iter()
                .any(|key| namespace.starts_with(&format!("agent.session.v2:{key}:")))
        });
        if self
            .connections
            .dock
            .as_ref()
            .is_some_and(|dock| !valid.contains(&dock.key))
        {
            self.connections.dock = None;
        }
        if *active == wanted {
            return;
        }
        let mut old = std::mem::take(&mut self.acp);
        let terminal = self.terminal_id.take();
        // A session whose profile was edited or removed is not kept, but what the user was
        // writing in it is: the draft, its chips and its queue move to the next session.
        let carried = match active.take() {
            Some(key) if valid.contains(&key) => {
                self.connections.inactive.insert(key, (old, terminal));
                None
            }
            _ => Some(old.take_composer()),
        };
        if let Some(previous) = wanted
            .as_ref()
            .and_then(|k| self.connections.inactive.remove(k))
        {
            (self.acp, self.terminal_id) = previous;
        }
        if let Some(composer) = carried {
            self.acp.adopt_composer(composer);
        }
        *active = wanted;
    }
}

impl App {
    pub(crate) fn sync_agent_profile(&mut self) {
        self.agent.sync_profile(&self.config);
    }

    /// Apply worktree events even when there is no chat view to draw.
    pub(crate) fn poll_chat_events(&mut self) {
        self.drain_worktree_acp_events();
        self.poll_parked_chats();
        self.poll_inactive_profiles();
        if self.agent.connections.dock.is_some() {
            self.with_dock_chat(|app| {
                app.drain_worktree_acp_events();
                app.poll_parked_chats();
            });
        }
        self.poll_docked_profiles();
    }

    pub(crate) fn route_acp_event(&mut self, generation: u64, event: AcpEvent) {
        if let Some(key) = self.parked_chat_key(generation)
            && key.0 == self.agent_session_key()
        {
            self.with_parked_chat(&key, |app| app.on_acp_event(event));
            return;
        }
        if self.agent.acp.connection_id == generation {
            self.on_acp_event(event);
        } else if self
            .agent
            .connections
            .dock
            .as_ref()
            .and_then(|dock| self.agent.connections.docked.get(&dock.key))
            .is_some_and(|session| session.connection_id == generation)
        {
            self.with_dock_chat(|app| app.on_acp_event(event));
        } else if let Some(session) = self
            .agent
            .connections
            .session_for(&mut self.agent.acp, generation)
        {
            session.push_pending_event(event);
        }
    }

    pub(super) fn agent_session_key(&self) -> String {
        let mut key = self.agent_history_key();
        if self.in_split_dock() {
            key.push_str(":dock");
        }
        key
    }

    pub(super) fn agent_history_key(&self) -> String {
        history_key(self.agent.connections.active.as_deref(), &self.root)
    }

    pub(crate) fn current_profile_name(&self) -> Option<&str> {
        // A chat started with no profile stays bound to the configured agent.
        if self.agent.connections.background == Some(background::Background::Unbound) {
            return None;
        }
        self.agent
            .connections
            .selection
            .as_deref()
            .or(self.config.agent.default_profile.as_deref())
    }

    pub(crate) fn select_agent_profile(&mut self, id: String) {
        let carried = self.chat_to_continue_on(&id);
        self.show_agent_profile(id);
        if let Some(session_id) = carried {
            self.continue_chat_here(&session_id);
        }
    }

    /// Brings `id` on show with its chats as they are: the chat on show stays with its own
    /// profile, where its tab finds it again.
    pub(super) fn show_agent_profile(&mut self, id: String) {
        self.agent.connections.selection = Some(id);
        self.sync_agent_profile();
        self.drain_worktree_acp_events();
    }

    /// API profiles share one history per workspace, so an idle open chat moves with the
    /// user to another API profile instead of staying behind.
    fn chat_to_continue_on(&self, next: &str) -> Option<String> {
        let api = |id: Option<&str>| {
            id.and_then(|id| self.config.agent.profiles.get(id))
                .is_some_and(|profile| profile.kind == AgentKind::Api)
        };
        (api(self.current_profile_name())
            && api(Some(next))
            && self.current_profile_name() != Some(next)
            && self.agent.acp.phase == super::AcpPhase::Idle)
            .then(|| self.agent.acp.session_id.clone())
            .flatten()
    }

    fn continue_chat_here(&mut self, session_id: &str) {
        if self.agent.acp.session_id.as_deref() == Some(session_id) {
            return;
        }
        if self.agent.acp.client.is_some() && self.agent.acp.phase == super::AcpPhase::Idle {
            self.switch_acp_session(session_id);
            return;
        }
        // Not connected yet: connecting resumes the remembered chat.
        self.agent.acp.session_id = None;
        self.remember_chat(session_id);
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
        let mut words = tiny_core::lsp::split_command(command)?.into_iter();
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
        let mut active_relays = std::collections::HashSet::new();
        let mut servers = Vec::new();
        for (id, spec) in &self.config.mcp.servers {
            if !granted(profile, id, spec) {
                continue;
            }
            let mut connector = server_connector(&exe, &self.home, id, spec);
            if spec.transport == tiny_core::config::McpTransport::StreamableHttp
                && spec.auth == tiny_core::config::AuthKind::Env
            {
                use std::collections::hash_map::Entry;
                let key = format!("{id}:{}", revision(spec));
                active_relays.insert(key.clone());
                let relay = match self.agent.acp.relays.entry(key) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => e.insert(tiny_core::agent::mcp_relay::Relay::start(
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
        self.agent
            .acp
            .relays
            .retain(|k, _| active_relays.contains(k));
        Ok(servers)
    }
}

#[cfg(test)]
mod tests;
