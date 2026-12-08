//! Window integration for `Cmd+L` (`"Agent: Open"`) and the `ACP` v1 client.

use std::path::Path;

use tiny_agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, PermissionOption, SessionSummary, SpawnOptions,
    ToolUpdate,
};
use tiny_config::AgentProtocol;

use crate::app::{App, BottomView, Msg};
use crate::markdown::view::MdView;
use crate::scm::diff::multi_buffer::MultiBufferReview;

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
    /// Inline multi-file hunk review toggled inside the Agent panel (`panel.rs`).
    pub(crate) inline_review: Option<MultiBufferReview>,
    next_rev: u64,
}

/// Mutable view into either the root `ACP` slot (`0`) or one worktree slot (`1..=N`).
pub(super) struct SlotMut<'a> {
    pub client: &'a mut Option<AcpClient>,
    pub capabilities: &'a mut AcpCapabilities,
    pub session_id: &'a mut Option<String>,
    pub sessions: &'a mut Vec<SessionSummary>,
    pub entries: &'a mut Vec<ChatEntry>,
    pub draft: &'a mut String,
    pub phase: &'a mut AcpPhase,
    pub next_rev: &'a mut u64,
    pub sandbox_id: Option<String>,
}

/// Upper bound on retained `ACP` chat entries in one session so multi-hour agent runs stay bounded.
pub(crate) const MAX_CHAT_ENTRIES: usize = 256;
const MAX_ENTRY_BYTES: usize = 256 << 10;

impl AcpSession {
    pub(crate) fn clamp_active_slot(&mut self) -> usize {
        if self.active_slot > self.worktree_slots.len() {
            self.active_slot = 0;
        }
        self.active_slot
    }

    pub(super) fn slot_mut(&mut self, slot: usize) -> Option<SlotMut<'_>> {
        if slot == 0 {
            return Some(SlotMut {
                client: &mut self.client,
                capabilities: &mut self.capabilities,
                session_id: &mut self.session_id,
                sessions: &mut self.sessions,
                entries: &mut self.entries,
                draft: &mut self.draft,
                phase: &mut self.phase,
                next_rev: &mut self.next_rev,
                sandbox_id: None,
            });
        }
        let wt = self.worktree_slots.get_mut(slot - 1)?;
        Some(SlotMut {
            client: &mut wt.client,
            capabilities: &mut wt.capabilities,
            session_id: &mut wt.session_id,
            sessions: &mut wt.sessions,
            entries: &mut wt.entries,
            draft: &mut wt.draft,
            phase: &mut wt.phase,
            next_rev: &mut wt.next_rev,
            sandbox_id: Some(wt.sandbox.id.clone()),
        })
    }
}

impl SlotMut<'_> {
    pub(super) fn push_entry(&mut self, entry: ChatEntry) {
        if self.entries.len() >= MAX_CHAT_ENTRIES {
            let excess = self.entries.len() + 1 - MAX_CHAT_ENTRIES;
            self.entries.drain(0..excess);
        }
        self.entries.push(entry);
    }

    pub(super) fn append_user(&mut self, chunk: &str) {
        if let Some(ChatEntry::User(prev)) = self.entries.last_mut()
            && prev.len() + chunk.len() <= MAX_ENTRY_BYTES
        {
            prev.push_str(chunk);
        } else {
            self.push_entry(ChatEntry::User(chunk.to_owned()));
        }
    }

    pub(super) fn append_markdown(&mut self, chunk: &str, thought: bool) {
        *self.next_rev = self.next_rev.wrapping_add(1).max(1);
        let rev = *self.next_rev;
        match (thought, self.entries.last_mut()) {
            (true, Some(ChatEntry::Thought { rev: r, text, .. }))
            | (false, Some(ChatEntry::Agent { rev: r, text, .. }))
                if text.len() + chunk.len() <= MAX_ENTRY_BYTES =>
            {
                text.push_str(chunk);
                *r = rev;
            }
            (true, _) => self.push_entry(ChatEntry::Thought {
                rev,
                text: chunk.to_owned(),
                view: MdView::default(),
            }),
            (false, _) => self.push_entry(ChatEntry::Agent {
                rev,
                text: chunk.to_owned(),
                view: MdView::default(),
            }),
        }
    }

    pub(super) fn merge_tool(&mut self, update: ToolUpdate) {
        if let Some(ChatEntry::Tool(existing)) = self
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
            self.push_entry(ChatEntry::Tool(update));
        }
    }
}

pub(super) fn session_choice_key(root: &Path) -> String {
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

    /// Sends a user prompt over the active `ACP` slot (starting the root agent if needed).
    pub(crate) fn send_acp_prompt(&mut self, text: &str) {
        self.drain_worktree_acp_events();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        self.send_slot_prompt(slot, trimmed);
    }

    pub(super) fn send_slot_prompt(&mut self, slot: usize, trimmed: &str) {
        if slot == 0 && self.agent.acp.client.is_none() {
            let cmd = self
                .config
                .agent
                .command
                .clone()
                .filter(|c| !c.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_owned());
            self.ensure_acp_started(&cmd);
        }
        let res = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            let Some(sid) = s.session_id.clone() else {
                trimmed.clone_into(s.draft);
                return;
            };
            let Some(client) = s.client.as_ref() else {
                if slot > 0 {
                    self.notify("Worktree ACP agent has exited", true);
                }
                return;
            };
            let out = client.prompt(&sid, trimmed);
            if out.is_ok() {
                s.push_entry(ChatEntry::User(trimmed.to_owned()));
                *s.phase = AcpPhase::Busy;
            }
            out
        };
        if let Err(err) = res {
            self.fail(err);
        }
    }

    /// Cancels an in-flight turn on the active `ACP` slot.
    pub(crate) fn cancel_active_acp(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        if let Some(s) = self.agent.acp.slot_mut(slot)
            && let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.as_deref())
        {
            let _ = client.cancel(sid);
            *s.phase = AcpPhase::Idle;
        }
    }

    /// Records the user's permission choice and sends the reply to the active `ACP` slot.
    pub(crate) fn answer_active_acp_permission(
        &mut self,
        entry_idx: usize,
        req_id: u64,
        opt_id: &str,
        opt_label: String,
    ) {
        let slot = self.agent.acp.clamp_active_slot();
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            if let Some(ChatEntry::Permission { chosen, .. }) = s.entries.get_mut(entry_idx) {
                *chosen = Some(opt_label);
            }
            if let Some(client) = s.client.as_ref() {
                let _ = client.answer_permission(req_id, Some(opt_id));
            }
        }
    }

    /// Starts a fresh `ACP` session on the active slot (`New Session` in the panel header).
    pub(crate) fn start_new_acp_session(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|s| {
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.phase = AcpPhase::Idle;
            Some(client.new_session())
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Switches to a previously saved `ACP` session on the active slot (`session/load`).
    pub(crate) fn switch_acp_session(&mut self, session_id: &str) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|s| {
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.phase = AcpPhase::Idle;
            Some(client.load_session(session_id))
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Handles one streamed `AcpEvent` for the root workspace slot on the UI thread.
    pub(crate) fn on_acp_event(&mut self, event: AcpEvent) {
        self.drain_worktree_acp_events();
        self.apply_acp_event(0, event);
    }
}
