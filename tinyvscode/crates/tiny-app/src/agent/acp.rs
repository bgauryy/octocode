//! Window integration for `Cmd+L` (`"Agent: Open"`) and the `ACP` v1 client.

use std::path::Path;

use tiny_agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, PermissionOption, SessionSummary, SpawnOptions,
    ToolUpdate,
};
use tiny_agent::event::AgentEvent;
use tiny_config::AgentProtocol;

use super::bridge::shown;
use crate::app::{App, BottomView, Msg};
use crate::markdown::view::MdView;

#[path = "acp_slots.rs"]
pub(crate) mod acp_slots;

pub(crate) const DEFAULT_AGENT_COMMAND: &str = "claude";

/// Which tab the right-hand agent panel is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AgentTab {
    #[default]
    Activity,
    Chat,
}

/// One item in the `ACP` conversation stream.
pub(crate) enum ChatEntry {
    User(String),
    Thought {
        rev: u64,
        text: String,
        view: MdView,
    },
    Agent {
        rev: u64,
        text: String,
        view: MdView,
    },
    Tool(ToolUpdate),
    Permission {
        request_id: u64,
        title: String,
        options: Vec<PermissionOption>,
        chosen: Option<String>,
    },
    Note(String),
}

/// Lifecycle phase of the `ACP` child session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AcpPhase {
    #[default]
    Idle,
    Starting,
    LoadingSaved,
    Busy,
}

/// Window-held state of the `ACP` session for this folder.
#[derive(Default)]
pub(crate) struct AcpSession {
    pub(crate) client: Option<AcpClient>,
    pub(crate) capabilities: AcpCapabilities,
    pub(crate) session_id: Option<String>,
    pub(crate) sessions: Vec<SessionSummary>,
    pub(crate) entries: Vec<ChatEntry>,
    pub(crate) draft: String,
    pub(crate) phase: AcpPhase,
    pub(crate) focus_input: bool,
    /// `0` = primary workspace root; `1..=4` = isolated `AgentSandbox` worktree slots.
    pub(crate) active_slot: usize,
    pub(crate) worktree_slots: Vec<acp_slots::WorktreeAgentSlot>,
    next_rev: u64,
}

/// Upper bound on retained `ACP` chat entries in one session so multi-hour agent runs stay bounded.
pub(crate) const MAX_CHAT_ENTRIES: usize = 256;
const MAX_ENTRY_BYTES: usize = 256 << 10;

impl AcpSession {
    fn bump_rev(&mut self) -> u64 {
        self.next_rev = self.next_rev.wrapping_add(1).max(1);
        self.next_rev
    }

    fn push_entry(&mut self, entry: ChatEntry) {
        if self.entries.len() >= MAX_CHAT_ENTRIES {
            let excess = self.entries.len() + 1 - MAX_CHAT_ENTRIES;
            self.entries.drain(0..excess);
        }
        self.entries.push(entry);
    }
}

fn session_choice_key(root: &Path) -> String {
    format!("agent.session:{}", root.display())
}

impl App {
    /// Opens or focuses the configured coding agent (`Cmd/Ctrl+L`, `"Agent: Open"`).
    pub(crate) fn open_agent(&mut self) {
        if self.restricted {
            self.notify("Trust this folder to run a coding agent in it", true);
            return;
        }
        let command = self
            .config
            .agent
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_owned());

        match self.config.agent.protocol {
            AgentProtocol::Terminal => {
                self.show_agent_panel = true;
                self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;
                self.agent.tab = AgentTab::Activity;
                if let Some(id) = self.agent.terminal_id
                    && let Some(idx) = self.terminals.iter().position(|t| t.id == id)
                {
                    self.active_terminal = idx;
                    self.show_terminal = true;
                    self.bottom_view = BottomView::Terminal;
                    self.focus_terminal = true;
                    return;
                }
                self.agent.terminal_id = self.spawn_agent_terminal(&command);
            }
            AgentProtocol::Acp => {
                self.show_agent_panel = true;
                self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;
                self.agent.tab = AgentTab::Chat;
                self.agent.acp.focus_input = true;
                self.ensure_acp_started(&command);
            }
        }
    }

    fn ensure_acp_started(&mut self, command: &str) {
        if self.agent.acp.client.is_some() || self.agent.acp.phase == AcpPhase::Starting {
            return;
        }
        if self.root.canonicalize().is_err() {
            self.notify("Could not resolve workspace root for ACP agent", true);
            return;
        }
        let roots = self.build_workspace_roots();
        self.agent.update_roots(roots);
        let sem = self
            .agent
            .shared_build_semaphore(self.config.agent.max_concurrent_builds);
        let bridge = self
            .agent
            .make_bridge(self.home.clone(), self.tx.clone(), self.ctx.clone());
        let options = SpawnOptions {
            command: command.to_owned(),
            root: self.root.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket: self.agent.socket().map(Path::to_owned),
            allow_terminal: !self.restricted,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: acp_slots::external_mcp_from_config(&self.config.mcp),
            env: Vec::new(),
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        match AcpClient::spawn(options, Box::new(bridge), move |ev| {
            let _ = tx.send(Msg::Acp(ev));
            ctx.request_repaint();
        }) {
            Ok(client) => {
                self.agent.acp.phase = AcpPhase::Starting;
                self.agent.acp.client = Some(client);
            }
            Err(err) => self.fail(err),
        }
    }

    /// Sends a user prompt over the active `ACP` session (starting the agent first if needed).
    pub(crate) fn send_acp_prompt(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.agent.acp.client.is_none() {
            let cmd = self
                .config
                .agent
                .command
                .clone()
                .filter(|c| !c.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_owned());
            self.ensure_acp_started(&cmd);
        }
        let Some(session_id) = self.agent.acp.session_id.clone() else {
            trimmed.clone_into(&mut self.agent.acp.draft);
            return;
        };
        let Some(client) = &self.agent.acp.client else {
            return;
        };
        match client.prompt(&session_id, trimmed) {
            Ok(()) => {
                self.agent
                    .acp
                    .push_entry(ChatEntry::User(trimmed.to_owned()));
                self.agent.acp.phase = AcpPhase::Busy;
            }
            Err(err) => self.fail(err),
        }
    }

    /// Starts a fresh `ACP` session (`New Session` in the panel header).
    pub(crate) fn start_new_acp_session(&mut self) {
        if let Some(client) = &self.agent.acp.client {
            self.agent.acp.entries.clear();
            self.agent.acp.phase = AcpPhase::Idle;
            if let Err(err) = client.new_session() {
                self.fail(err);
            }
        }
    }

    /// Switches to a previously saved `ACP` session (`session/load`).
    pub(crate) fn switch_acp_session(&mut self, session_id: &str) {
        if let Some(client) = &self.agent.acp.client {
            self.agent.acp.entries.clear();
            self.agent.acp.phase = AcpPhase::Idle;
            if let Err(err) = client.load_session(session_id) {
                self.fail(err);
            }
        }
    }

    /// Handles one streamed `AcpEvent` on the UI thread.
    pub(crate) fn on_acp_event(&mut self, event: AcpEvent) {
        match event {
            AcpEvent::Initialized(caps) => self.on_acp_initialized(caps),
            AcpEvent::SessionReady { session_id } => {
                self.agent.acp.phase = AcpPhase::Idle;
                if let Some(store) = &self.store {
                    let _ = store.set_choice(&session_choice_key(&self.root), Some(&session_id));
                }
                self.agent.acp.session_id = Some(session_id);
                if self.agent.acp.capabilities.can_list_sessions
                    && let Some(client) = &self.agent.acp.client
                {
                    let _ = client.list_sessions();
                }
                let queued = std::mem::take(&mut self.agent.acp.draft);
                if !queued.trim().is_empty() && self.agent.acp.phase != AcpPhase::Busy {
                    self.send_acp_prompt(&queued);
                }
            }
            AcpEvent::SessionsListed(list) => self.agent.acp.sessions = list,
            AcpEvent::UserChunk { text, .. } => self.append_acp_user(&text),
            AcpEvent::AgentChunk { text, .. } => self.append_acp_markdown(&text, false),
            AcpEvent::ThoughtChunk { text, .. } => self.append_acp_markdown(&text, true),
            AcpEvent::ToolCall { update, .. } => self.on_acp_tool(update),
            AcpEvent::PermissionRequest {
                request_id,
                title,
                options,
                ..
            } => {
                self.agent.acp.push_entry(ChatEntry::Permission {
                    request_id,
                    title,
                    options,
                    chosen: None,
                });
            }
            AcpEvent::TurnFinished { .. } => self.agent.acp.phase = AcpPhase::Idle,
            AcpEvent::Error(err) => {
                if self.agent.acp.phase == AcpPhase::LoadingSaved {
                    self.agent.acp.phase = AcpPhase::Starting;
                    if let Some(client) = &self.agent.acp.client {
                        let _ = client.new_session();
                        return;
                    }
                }
                self.agent.acp.phase = AcpPhase::Idle;
                self.agent.acp.push_entry(ChatEntry::Note(err.clone()));
                self.notify(format!("ACP agent: {err}"), true);
            }
            AcpEvent::Exited(detail) => {
                self.agent.acp.phase = AcpPhase::Idle;
                self.agent.acp.client = None;
                let msg = detail.unwrap_or_else(|| "ACP agent exited".to_owned());
                self.agent.acp.push_entry(ChatEntry::Note(msg));
            }
        }
    }

    fn on_acp_initialized(&mut self, caps: AcpCapabilities) {
        let can_load = caps.can_load_session;
        let can_list = caps.can_list_sessions;
        self.agent.acp.capabilities = caps;
        let saved: Option<String> = if can_load {
            self.store
                .as_ref()
                .and_then(|s| s.choice(&session_choice_key(&self.root)).ok().flatten())
        } else {
            None
        };
        let Some(client) = &self.agent.acp.client else {
            return;
        };
        if can_list {
            let _ = client.list_sessions();
        }
        let res = if let Some(sid) = saved {
            self.agent.acp.phase = AcpPhase::LoadingSaved;
            client.load_session(&sid)
        } else {
            client.new_session()
        };
        if let Err(err) = res {
            self.fail(err);
        }
    }

    fn append_acp_user(&mut self, chunk: &str) {
        if let Some(ChatEntry::User(prev)) = self.agent.acp.entries.last_mut()
            && prev.len() + chunk.len() <= MAX_ENTRY_BYTES
        {
            prev.push_str(chunk);
        } else {
            self.agent.acp.push_entry(ChatEntry::User(chunk.to_owned()));
        }
    }

    fn append_acp_markdown(&mut self, chunk: &str, thought: bool) {
        let rev = self.agent.acp.bump_rev();
        match (thought, self.agent.acp.entries.last_mut()) {
            (true, Some(ChatEntry::Thought { rev: r, text, .. }))
            | (false, Some(ChatEntry::Agent { rev: r, text, .. }))
                if text.len() + chunk.len() <= MAX_ENTRY_BYTES =>
            {
                text.push_str(chunk);
                *r = rev;
            }
            (true, _) => self.agent.acp.push_entry(ChatEntry::Thought {
                rev,
                text: chunk.to_owned(),
                view: MdView::default(),
            }),
            (false, _) => self.agent.acp.push_entry(ChatEntry::Agent {
                rev,
                text: chunk.to_owned(),
                view: MdView::default(),
            }),
        }
    }

    fn on_acp_tool(&mut self, update: ToolUpdate) {
        let client_name = if self.agent.acp.capabilities.agent_name.is_empty() {
            "acp".to_owned()
        } else {
            self.agent.acp.capabilities.agent_name.clone()
        };
        let mut event = AgentEvent::now(
            format!("acp.{}", update.id),
            client_name,
            update.title.clone(),
            update.outcome.clone(),
        );
        if let Some((path, line)) = update.locations.first() {
            event = event.with_target(shown(Path::new(path)), *line, update.has_diff);
        }
        self.agent.activity.upsert(event);

        if let Some(ChatEntry::Tool(existing)) = self
            .agent
            .acp
            .entries
            .iter_mut()
            .find(|e| matches!(e, ChatEntry::Tool(t) if t.id == update.id))
        {
            let mut merged = update;
            if merged.locations.is_empty() {
                merged.locations.clone_from(&existing.locations);
            }
            merged.has_diff |= existing.has_diff;
            *existing = merged;
        } else {
            self.agent.acp.push_entry(ChatEntry::Tool(update));
        }
    }
}
