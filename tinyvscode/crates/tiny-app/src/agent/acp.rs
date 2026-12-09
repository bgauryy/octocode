//! Window integration for `Cmd+L` (`"Agent: Open"`) and the `ACP` v1 client.

use super::connections::Launch;
use crate::agent::inline_review::ChatReviews;
use tiny_core::agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, PermissionOption, SessionSummary, SpawnOptions,
    ToolUpdate,
};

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
    Image(crate::markdown::chat::Picture),
    Thought {
        rev: u64,
        text: String,
        view: MdView,
    },
    Agent {
        state: chat_text::ReplyState,
        rev: u64,
        text: String,
        view: MdView,
    },
    Continuation {
        state: chat_text::ReplyState,
        role: chat_text::Role,
        text: String,
    },
    Plan {
        entries: Vec<tiny_core::agent::acp::PlanEntry>,
        outcome: super::chat_plan::PlanOutcome,
    },
    Tool(ToolUpdate),

    Note(String),
}

pub(super) struct Permission {
    pub request_id: u64,
    pub kind: tiny_core::agent::acp::PromptKind,
    pub title: String,
    pub options: Vec<PermissionOption>,
    pub custom_draft: String,
}

/// Lifecycle phase of the `ACP` child session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AcpPhase {
    #[default]
    Idle,
    Starting,
    LoadingSaved,
    NeedsAuthentication,
    Authenticating,
    Configuring,
    Compacting,
    Cancelling,
    Busy,
}

/// Window-held state of the `ACP` session for this folder.
#[derive(Default)]
pub(crate) struct AcpSession {
    pub(crate) client: Option<AcpClient>,
    pub(crate) capabilities: AcpCapabilities,
    pub(super) models: Option<tiny_core::agent::acp::ModelOptions>,
    pub(super) modes: Option<tiny_core::agent::acp::ModeOptions>,
    pub(super) cache_policies: Option<tiny_core::agent::acp::ModeOptions>,
    pub(crate) session_id: Option<String>,
    pub(crate) sessions: Vec<SessionSummary>,
    pub(super) browser: super::sessions_view::SessionBrowser,
    pub(super) pending: Vec<Permission>,
    pub(crate) entries: Vec<ChatEntry>,
    pub(super) omitted_entries: usize,
    pub(super) context: super::editor_context::DraftContext,
    pub(crate) draft: String,
    pub(crate) submitted: Option<String>,
    pub(super) drafts: std::collections::HashMap<String, String>,
    pub(crate) pending_events: std::collections::VecDeque<AcpEvent>,
    pub(crate) connection_id: u64,
    pub(super) relays: std::collections::HashMap<String, tiny_core::agent::mcp_relay::Relay>,
    pub(crate) phase: AcpPhase,
    pub(crate) focus_input: bool,
    pub(super) open_model_menu_when_ready: bool,
    /// `0` = primary workspace root; `1..=4` = isolated `AgentSandbox` worktree slots.
    pub(crate) active_slot: usize,
    pub(crate) worktree_slots: Vec<acp_slots::WorktreeAgentSlot>,
    /// Inline multi-file hunk review toggled inside the Agent panel (`panel.rs`).
    pub(super) reviews: ChatReviews,
    next_rev: u64,
}

/// Mutable view into either the root `ACP` slot (`0`) or one worktree slot (`1..=N`).
pub(super) struct SlotMut<'a> {
    pub client: &'a mut Option<AcpClient>,
    pub capabilities: &'a mut AcpCapabilities,
    pub models: &'a mut Option<tiny_core::agent::acp::ModelOptions>,
    pub modes: &'a mut Option<tiny_core::agent::acp::ModeOptions>,
    pub cache_policies: &'a mut Option<tiny_core::agent::acp::ModeOptions>,
    pub session_id: &'a mut Option<String>,
    pub sessions: &'a mut Vec<SessionSummary>,
    pub pending: &'a mut Vec<Permission>,
    pub entries: &'a mut Vec<ChatEntry>,
    pub omitted_entries: &'a mut usize,
    pub submitted: &'a mut Option<String>,
    pub context: Option<&'a mut super::editor_context::DraftContext>,
    pub draft: &'a mut String,
    pub drafts: &'a mut std::collections::HashMap<String, String>,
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
                models: &mut self.models,
                modes: &mut self.modes,
                cache_policies: &mut self.cache_policies,
                session_id: &mut self.session_id,
                sessions: &mut self.sessions,
                pending: &mut self.pending,
                entries: &mut self.entries,
                omitted_entries: &mut self.omitted_entries,
                submitted: &mut self.submitted,
                context: Some(&mut self.context),
                draft: &mut self.draft,
                drafts: &mut self.drafts,
                phase: &mut self.phase,
                next_rev: &mut self.next_rev,
                sandbox_id: None,
            });
        }
        let wt = self.worktree_slots.get_mut(slot - 1)?;
        Some(SlotMut {
            client: &mut wt.client,
            capabilities: &mut wt.capabilities,
            models: &mut wt.models,
            modes: &mut wt.modes,
            cache_policies: &mut wt.cache_policies,
            session_id: &mut wt.session_id,
            sessions: &mut wt.sessions,
            pending: &mut wt.pending,
            entries: &mut wt.entries,
            omitted_entries: &mut wt.omitted_entries,
            submitted: &mut wt.submitted,
            context: None,
            draft: &mut wt.draft,
            drafts: &mut wt.drafts,
            phase: &mut wt.phase,
            next_rev: &mut wt.next_rev,
            sandbox_id: Some(wt.sandbox.id.clone()),
        })
    }
}

#[path = "chat_text.rs"]
pub(super) mod chat_text;

#[path = "chat_entries.rs"]
mod entries;

impl App {
    pub(super) fn slot_accepts_event(&mut self, slot: usize, event: &AcpEvent) -> bool {
        event.bound_session().is_none_or(|id| {
            self.agent
                .acp
                .slot_mut(slot)
                .is_some_and(|s| s.session_id.as_deref() == Some(id))
        })
    }

    /// Opens or focuses the configured coding agent (`Cmd/Ctrl+L`, `"Agent: Open"`).
    pub(crate) fn open_agent(&mut self) {
        if self.restricted {
            self.notify("Trust this folder to run a coding agent in it", true);
            return;
        }
        self.sync_agent_profile();
        let launch = match self.agent_launch() {
            Ok(launch) => launch,
            Err(err) => return self.fail(err),
        };
        match launch {
            Launch::Terminal(program, args) => {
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
                self.agent.terminal_id = self.spawn_agent_terminal(program, args);
            }
            Launch::Structured { .. } => {
                self.focus_structured_chat();
                self.ensure_acp_started(launch);
            }
        }
    }

    pub(super) fn ensure_acp_started(&mut self, launch: Launch) {
        let Launch::Structured {
            program,
            args,
            pass_env,
        } = launch
        else {
            return;
        };
        if self.restricted || self.workspace_spec.is_empty() {
            return;
        }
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
        let servers = match self.managed_mcp_servers() {
            Ok(s) => s,
            Err(e) => return self.fail(e),
        };
        let relay_env = super::connections::relay_environment(&servers);
        let options = SpawnOptions {
            command: program,
            args,
            pass_env,
            root: self.root.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket: self.agent.socket().map(std::path::Path::to_owned),
            allow_terminal: !self.restricted,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: servers,
            env: relay_env,
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let generation = self.agent.connections.next_generation();
        self.agent.acp.reviews = ChatReviews::default();
        self.agent.acp.connection_id = generation;
        match AcpClient::spawn(options, Box::new(bridge), move |ev| {
            let _ = tx.send(Msg::Acp(generation, ev));
            ctx.request_repaint();
        }) {
            Ok(client) => {
                self.agent.acp.phase = AcpPhase::Starting;
                self.agent.acp.client = Some(client);
            }
            Err(err) => self.fail(err),
        }
    }

    /// Cancels an in-flight turn on the active `ACP` slot.
    pub(crate) fn cancel_active_acp(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        if let Some(mut s) = self.agent.acp.slot_mut(slot)
            && *s.phase == AcpPhase::Busy
            && let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.as_deref())
        {
            let cancel = client.cancel(sid);
            s.close_permissions();
            *s.phase = AcpPhase::Cancelling;
            if let Err(err) = cancel {
                self.fail(err);
            }
        }
    }

    /// End the local connection when the agent hasn't acknowledged a requested stop.
    pub(in crate::agent) fn disconnect_stopping_chat(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        if let Some(s) = self.agent.acp.slot_mut(slot)
            && *s.phase == AcpPhase::Cancelling
            && let Some(client) = s.client.as_mut()
            && let Err(err) = client.disconnect()
        {
            self.fail(err);
        }
    }

    /// Starts a fresh `ACP` session on the active slot (`New Session` in the panel header).
    pub(crate) fn start_new_acp_session(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|mut s| {
            if *s.phase != AcpPhase::Idle {
                return None;
            }
            s.switch_draft(None);
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.omitted_entries = 0;
            *s.models = None;
            *s.modes = None;
            *s.cache_policies = None;
            *s.session_id = None;
            *s.phase = AcpPhase::Starting;
            *s.submitted = None;
            Some(client.new_session())
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Forks the active idle `ACP` session into a new durable `sessionId` sharing its warm prefix.
    pub(crate) fn fork_active_acp_session(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|s| {
            if *s.phase != AcpPhase::Idle || !s.capabilities.can_compact_session {
                return None;
            }
            let sid = s.session_id.clone()?;
            let client = s.client.as_ref()?;
            *s.phase = AcpPhase::Configuring;
            Some(client.fork_session(&sid))
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Switches to a previously saved `ACP` session on the active slot (`session/load`).
    pub(crate) fn switch_acp_session(&mut self, session_id: &str) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|mut s| {
            if *s.phase != AcpPhase::Idle {
                return None;
            }
            s.switch_draft(Some(session_id));
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.omitted_entries = 0;
            *s.models = None;
            *s.modes = None;
            *s.cache_policies = None;
            *s.session_id = Some(session_id.to_owned());
            *s.phase = AcpPhase::LoadingSaved;
            *s.submitted = None;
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
