//! Parallel `AgentSandbox` worktree slots (`<= 4`) with per-worktree `MCP` socket isolation,
//! per-slot chat state/event channels, a shared [`BuildSemaphore`] (`T10` / `V5`), and
//! `[mcp.servers.<name>]` forwarding (`T9` / `V7`).

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use anyhow::{Result, bail};
use tiny_agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, ExternalMcpServer, SessionSummary, SpawnOptions,
    ToolUpdate,
};
use tiny_agent::event::AgentEvent;
use tiny_agent::exec::BuildSemaphore;
use tiny_config::McpConfig;
use tiny_git::{AgentSandbox, MAX_SANDBOXES_PER_REPO};

use super::super::bridge::shown;
use super::super::listen::ListenerHandle;
use super::{AcpPhase, ChatEntry, DEFAULT_AGENT_COMMAND, session_choice_key};
use crate::app::{App, Msg};

const MAX_EVENTS_PER_POLL: usize = 64;

/// One isolated `AgentSandbox` worktree `ACP` session running alongside the root slot.
///
/// Owns its dedicated [`ListenerHandle`] bound solely to `sandbox.worktree_path`, its live
/// [`AcpClient`], and its isolated chat stream (`entries`, `session_id`, `phase`, `draft`, `rx`).
pub(crate) struct WorktreeAgentSlot {
    pub(crate) sandbox: AgentSandbox,
    pub(crate) listener: ListenerHandle,
    pub(crate) client: Option<AcpClient>,
    pub(crate) capabilities: AcpCapabilities,
    pub(crate) session_id: Option<String>,
    pub(crate) sessions: Vec<SessionSummary>,
    pub(crate) entries: Vec<ChatEntry>,
    pub(crate) draft: String,
    pub(crate) phase: AcpPhase,
    pub(crate) rx: Receiver<AcpEvent>,
    pub(super) next_rev: u64,
}

impl WorktreeAgentSlot {
    /// Socket path (`TINYEDITOR_SOCKET`) bound exclusively to this slot's worktree root.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "queried by worktree socket isolation tests")
    )]
    pub(crate) fn socket(&self) -> Option<&Path> {
        self.listener.primary_socket()
    }
}

pub(crate) fn external_mcp_from_config(mcp: &McpConfig) -> Vec<ExternalMcpServer> {
    mcp.servers
        .iter()
        .filter(|(name, spec)| name.as_str() != "tinyeditor" && !spec.command.trim().is_empty())
        .map(|(name, spec)| ExternalMcpServer {
            name: name.clone(),
            command: spec.command.clone(),
            args: spec.args.clone(),
            env: spec
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
        .collect()
}

impl App {
    /// Creates a new isolated `AgentSandbox` worktree (`<= 4`), binds a dedicated `MCP` socket
    /// confined to `sandbox.worktree_path`, and spawns an `ACP` agent sharing [`BuildSemaphore`].
    pub(crate) fn spawn_worktree_acp_slot(&mut self) -> Result<usize> {
        if self.restricted {
            bail!("Trust this folder before starting a worktree agent");
        }
        if self.agent.acp.worktree_slots.len() >= MAX_SANDBOXES_PER_REPO {
            bail!("Maximum {MAX_SANDBOXES_PER_REPO} parallel worktree agents reached");
        }
        let sandbox = AgentSandbox::create(&self.home, &self.root, None)?;
        let sem: Arc<BuildSemaphore> = self
            .agent
            .shared_build_semaphore(self.config.agent.max_concurrent_builds);
        let bridge = self.agent.make_sandbox_bridge(
            self.home.clone(),
            &sandbox.worktree_path,
            self.config.exclude_globs.clone(),
            self.tx.clone(),
            self.ctx.clone(),
        );
        let mut listener = ListenerHandle::default();
        if let Err(err) = listener.ensure_bound(
            &self.home,
            std::slice::from_ref(&sandbox.worktree_path),
            &bridge,
        ) {
            let _ = AgentSandbox::remove(&self.home, &self.root, &sandbox.id);
            return Err(err);
        }
        let command = self
            .config
            .agent
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_owned());
        let options = SpawnOptions {
            command,
            root: sandbox.worktree_path.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket: listener.primary_socket().map(Path::to_owned),
            allow_terminal: true,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: external_mcp_from_config(&self.config.mcp),
            // The sandbox's own ports, temp folder and build output, for the agent and its commands.
            env: sandbox
                .env_vars()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        };
        let (slot_tx, slot_rx) = channel();
        let ctx = self.ctx.clone();
        let client = match AcpClient::spawn(options, Box::new(bridge), move |ev: AcpEvent| {
            let _ = slot_tx.send(ev);
            ctx.request_repaint();
        }) {
            Ok(client) => client,
            Err(err) => {
                drop(listener);
                let _ = AgentSandbox::remove(&self.home, &self.root, &sandbox.id);
                return Err(err);
            }
        };
        self.agent.acp.worktree_slots.push(WorktreeAgentSlot {
            sandbox,
            listener,
            client: Some(client),
            capabilities: AcpCapabilities::default(),
            session_id: None,
            sessions: Vec::new(),
            entries: Vec::new(),
            draft: String::new(),
            phase: AcpPhase::Starting,
            rx: slot_rx,
            next_rev: 0,
        });
        let new_slot = self.agent.acp.worktree_slots.len();
        self.agent.acp.active_slot = new_slot;
        Ok(new_slot)
    }

    /// Closes worktree slot `slot_idx`, stopping its agent process and `MCP` socket immediately
    /// and removing its git worktree sandbox on a background worker.
    pub(crate) fn close_worktree_acp_slot(&mut self, slot_idx: usize) {
        if slot_idx >= self.agent.acp.worktree_slots.len() {
            return;
        }
        let slot = self.agent.acp.worktree_slots.remove(slot_idx);
        let sandbox_id = slot.sandbox.id.clone();
        // Dropping `slot` kills `AcpClient` and stops `ListenerHandle` immediately.
        drop(slot);
        let removed_tab = slot_idx + 1;
        if self.agent.acp.active_slot == removed_tab {
            self.agent.acp.active_slot = slot_idx;
        } else if self.agent.acp.active_slot > removed_tab {
            self.agent.acp.active_slot -= 1;
        }
        let (home, root) = (self.home.clone(), self.root.clone());
        self.spawn(move || {
            let _ = AgentSandbox::remove(&home, &root, &sandbox_id);
            Msg::Quiet(Ok(()))
        });
    }

    /// Drains queued [`AcpEvent`]s from every live worktree slot without touching root chat state.
    pub(crate) fn drain_worktree_acp_events(&mut self) {
        let count = self.agent.acp.worktree_slots.len();
        let mut capped = false;
        for slot_idx in 0..count {
            let mut batch = Vec::new();
            while batch.len() < MAX_EVENTS_PER_POLL {
                let Ok(ev) = self.agent.acp.worktree_slots[slot_idx].rx.try_recv() else {
                    break;
                };
                batch.push(ev);
            }
            if batch.len() == MAX_EVENTS_PER_POLL {
                capped = true;
            }
            for ev in batch {
                self.apply_acp_event(slot_idx + 1, ev);
            }
        }
        if capped {
            self.ctx.request_repaint();
        }
    }

    /// Applies one streamed [`AcpEvent`] to slot `slot` (`0` = root, `1..=N` = worktree slot).
    pub(super) fn apply_acp_event(&mut self, slot: usize, event: AcpEvent) {
        match event {
            AcpEvent::Initialized(caps) => self.on_slot_initialized(slot, caps),
            AcpEvent::SessionReady { session_id } => self.on_slot_ready(slot, session_id),
            AcpEvent::SessionsListed(list) => {
                if let Some(s) = self.agent.acp.slot_mut(slot) {
                    *s.sessions = list;
                }
            }
            AcpEvent::UserChunk { text, .. } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.append_user(&text);
                }
            }
            AcpEvent::AgentChunk { text, .. } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.append_markdown(&text, false);
                }
            }
            AcpEvent::ThoughtChunk { text, .. } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.append_markdown(&text, true);
                }
            }
            AcpEvent::ToolCall { update, .. } => self.on_slot_tool(slot, update),
            AcpEvent::PermissionRequest {
                request_id,
                title,
                options,
                ..
            } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.push_entry(ChatEntry::Permission {
                        request_id,
                        title,
                        options,
                        chosen: None,
                    });
                }
            }
            AcpEvent::TurnFinished { .. } => {
                if let Some(s) = self.agent.acp.slot_mut(slot) {
                    *s.phase = AcpPhase::Idle;
                }
            }
            AcpEvent::Error(err) => self.on_slot_error(slot, &err),
            AcpEvent::Exited(detail) => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    *s.phase = AcpPhase::Idle;
                    *s.client = None;
                    let fallback =
                        ["ACP agent exited", "Worktree ACP agent exited"][usize::from(slot > 0)];
                    s.push_entry(ChatEntry::Note(
                        detail.unwrap_or_else(|| fallback.to_owned()),
                    ));
                }
            }
        }
    }

    fn on_slot_ready(&mut self, slot: usize, session_id: String) {
        if slot == 0
            && let Some(store) = &self.store
        {
            let _ = store.set_choice(&session_choice_key(&self.root), Some(&session_id));
        }
        let queued = {
            let Some(s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            *s.phase = AcpPhase::Idle;
            *s.session_id = Some(session_id);
            if s.capabilities.can_list_sessions
                && let Some(client) = s.client.as_ref()
            {
                let _ = client.list_sessions();
            }
            std::mem::take(s.draft)
        };
        if !queued.trim().is_empty() {
            self.send_slot_prompt(slot, queued.trim());
        }
    }

    fn on_slot_initialized(&mut self, slot: usize, caps: AcpCapabilities) {
        let can_load = slot == 0 && caps.can_load_session;
        let can_list = caps.can_list_sessions;
        let saved: Option<String> = if can_load {
            self.store
                .as_ref()
                .and_then(|s| s.choice(&session_choice_key(&self.root)).ok().flatten())
        } else {
            None
        };
        let res = {
            let Some(s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            *s.capabilities = caps;
            let Some(client) = s.client.as_ref() else {
                return;
            };
            if can_list {
                let _ = client.list_sessions();
            }
            if let Some(sid) = saved {
                *s.phase = AcpPhase::LoadingSaved;
                client.load_session(&sid)
            } else {
                client.new_session()
            }
        };
        if let Err(err) = res {
            self.fail(err);
        }
    }

    fn on_slot_error(&mut self, slot: usize, err: &str) {
        let notice = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            if *s.phase == AcpPhase::LoadingSaved {
                *s.phase = AcpPhase::Starting;
                if let Some(client) = s.client.as_ref() {
                    let _ = client.new_session();
                    return;
                }
            }
            *s.phase = AcpPhase::Idle;
            s.push_entry(ChatEntry::Note(err.to_owned()));
            match &s.sandbox_id {
                Some(sb) => format!("Worktree ACP ({sb}): {err}"),
                None => format!("ACP agent: {err}"),
            }
        };
        self.notify(notice, true);
    }

    fn on_slot_tool(&mut self, slot: usize, update: ToolUpdate) {
        let (event_id, client_name) = {
            let Some(s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            let base = if s.capabilities.agent_name.is_empty() {
                "acp"
            } else {
                s.capabilities.agent_name.as_str()
            };
            match &s.sandbox_id {
                Some(sb) => (format!("acp.{sb}.{}", update.id), format!("{base} [{sb}]")),
                None => (format!("acp.{}", update.id), base.to_owned()),
            }
        };
        let mut event = AgentEvent::now(
            event_id,
            client_name,
            update.title.clone(),
            update.outcome.clone(),
        );
        if let Some((path, line)) = update.locations.first() {
            event = event.with_target(shown(Path::new(path)), *line, update.has_diff);
        }
        self.agent.activity.upsert(event);
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            s.merge_tool(update);
        }
    }
}
