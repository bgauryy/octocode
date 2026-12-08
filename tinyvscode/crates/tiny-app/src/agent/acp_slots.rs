//! Parallel `AgentSandbox` worktree slots (`<= 4`) with per-worktree `MCP` socket isolation,
//! per-slot chat state/event channels, a shared [`BuildSemaphore`] (`T10` / `V5`), and
//! `[mcp.servers.<name>]` forwarding (`T9` / `V7`).

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use crate::agent::connections::Launch;
use anyhow::{Result, bail};
use tiny_agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, SessionSummary, SpawnOptions, ToolUpdate,
};
use tiny_agent::exec::BuildSemaphore;
use tiny_git::{AgentSandbox, MAX_SANDBOXES_PER_REPO};

use super::super::listen::ListenerHandle;
use super::{AcpPhase, ChatEntry};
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
    pub(crate) submitted: Option<String>,
    pub(super) drafts: std::collections::HashMap<String, String>,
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
        self.sync_agent_profile();
        let (program, args, pass_env) = match self.agent_launch()? {
            Launch::Structured {
                program,
                args,
                pass_env,
            } => (program, args, pass_env),
            Launch::Terminal(program, args) if self.current_profile_name().is_none() => {
                (program, Some(args), Vec::new())
            }
            Launch::Terminal(..) => bail!("Select a structured agent for worktree chat"),
        };
        let servers = self.managed_mcp_servers()?;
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
        let relay_env = crate::agent::connections::relay_environment(&servers);
        let options = SpawnOptions {
            command: program,
            args,
            pass_env,
            root: sandbox.worktree_path.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket: listener.primary_socket().map(Path::to_owned),
            allow_terminal: true,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: servers,
            // The sandbox's own ports, temp folder and build output, for the agent and its commands.
            env: sandbox
                .env_vars()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .chain(relay_env)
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
            submitted: None,
            drafts: std::collections::HashMap::new(),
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
        let events = std::mem::take(&mut self.agent.acp.pending_events);
        for event in events {
            self.apply_acp_event(0, event);
        }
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
        let target = match &event {
            AcpEvent::UserChunk { session_id, .. }
            | AcpEvent::AgentChunk { session_id, .. }
            | AcpEvent::ThoughtChunk { session_id, .. }
            | AcpEvent::ToolCall { session_id, .. }
            | AcpEvent::PermissionRequest { session_id, .. }
            | AcpEvent::TurnFinished { session_id, .. } => Some(session_id),
            _ => None,
        };
        if let Some(id) = target
            && self
                .agent
                .acp
                .slot_mut(slot)
                .is_none_or(|s| s.session_id.as_ref() != Some(id))
        {
            return;
        }
        match event {
            AcpEvent::Initialized(caps) => self.on_slot_initialized(slot, caps),
            AcpEvent::SessionReady { session_id } => self.on_slot_ready(slot, session_id),
            AcpEvent::AuthenticationRequired(message) => self.require_agent_auth(slot, message),
            AcpEvent::Authenticated => self.resume_after_auth(slot),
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
                    if s.capabilities.can_list_sessions {
                        self.agent.acp.browser.mark_stale(slot);
                    }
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
            let _ = store.set_choice(&self.agent_session_key(), Some(&session_id));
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
            s.submitted.take()
        };
        if let Some(queued) = queued {
            self.send_slot_prompt(slot, &queued);
        }
    }

    fn on_slot_initialized(&mut self, slot: usize, caps: AcpCapabilities) {
        let can_load = slot == 0 && caps.can_load_session;
        let can_list = caps.can_list_sessions;
        let saved: Option<String> = if can_load {
            self.store
                .as_ref()
                .and_then(|s| s.choice(&self.agent_session_key()).ok().flatten())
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
                *s.session_id = Some(sid.clone());
                client.load_session(&sid)
            } else {
                client.new_session()
            }
        };
        if let Err(err) = res {
            self.fail(err);
        }
    }

    pub(in crate::agent) fn on_slot_error(&mut self, slot: usize, err: &str) {
        let notice = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            if *s.phase == AcpPhase::LoadingSaved {
                *s.phase = AcpPhase::Starting;
                if let Some(client) = s.client.as_ref() {
                    *s.session_id = None;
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
        let generation = self.agent.acp.connection_id;
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            self.agent
                .activity
                .upsert(s.merge_tool(update, generation, slot));
        }
    }
}
