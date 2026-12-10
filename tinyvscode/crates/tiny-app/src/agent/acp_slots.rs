//! Parallel `AgentSandbox` worktree slots (`<= 4`) with per-worktree `MCP` socket isolation,
//! per-slot chat state/event channels, a shared [`BuildSemaphore`] (`T10` / `V5`), and
//! `[mcp.servers.<name>]` forwarding (`T9` / `V7`).

use std::path::Path;
use std::sync::mpsc::Receiver;

use crate::agent::inline_review::ChatReviews;
use anyhow::{Result, bail};
use tiny_core::agent::acp::{AcpCapabilities, AcpClient, AcpEvent, SessionSummary};
use tiny_core::git::{AgentSandbox, MAX_SANDBOXES_PER_REPO};

use super::super::ListenerHandle;
use super::{AcpPhase, ChatEntry, NoteKind};
use crate::app::{App, Msg};

#[path = "acp_slots/process.rs"]
mod process;

const MAX_EVENTS_PER_POLL: usize = 64;

/// One isolated `AgentSandbox` worktree `ACP` session running alongside the root slot.
///
/// Owns its dedicated [`ListenerHandle`] bound solely to `sandbox.worktree_path`, its live
/// [`AcpClient`], and its isolated chat stream (`entries`, `session_id`, `phase`, `draft`, `rx`).
pub(crate) struct WorktreeAgentSlot {
    pub(crate) sandbox: AgentSandbox,
    pub(crate) listener: ListenerHandle,
    bridge: crate::agent::Bridge,
    pub(crate) client: Option<AcpClient>,
    pub(crate) capabilities: AcpCapabilities,
    pub(in crate::agent) models: Option<tiny_core::agent::acp::ModelOptions>,
    pub(in crate::agent) cache_policies: Option<tiny_core::agent::acp::ModeOptions>,
    pub(crate) session_id: Option<String>,
    pub(crate) sessions: Vec<SessionSummary>,
    pub(in crate::agent) pending: Vec<super::Permission>,
    pub(in crate::agent) reviews: ChatReviews,
    pub(crate) entries: Vec<ChatEntry>,
    pub(in crate::agent) omitted_entries: usize,
    pub(crate) draft: String,
    pub(in crate::agent) queue: super::queue::PromptQueue,
    pub(in crate::agent) turn: super::turn::TurnState,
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
        let sandbox = AgentSandbox::create(&self.home, &self.root, None)?;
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
        let (client, slot_rx) = match self.spawn_sandbox_process(
            &sandbox,
            bridge.clone(),
            listener.primary_socket().map(Path::to_owned),
        ) {
            Ok(process) => process,
            Err(err) => {
                drop(listener);
                let _ = AgentSandbox::remove(&self.home, &self.root, &sandbox.id);
                return Err(err);
            }
        };
        self.agent.acp.worktree_slots.push(WorktreeAgentSlot {
            sandbox,
            listener,
            bridge,
            client: Some(client),
            capabilities: AcpCapabilities::default(),
            models: None,
            cache_policies: None,
            session_id: None,
            sessions: Vec::new(),
            pending: Vec::new(),
            reviews: ChatReviews::default(),
            entries: Vec::new(),
            omitted_entries: 0,
            draft: String::new(),
            queue: super::queue::PromptQueue::default(),
            turn: super::turn::TurnState::default(),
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

    /// Applies one streamed [`AcpEvent`] to slot `slot` (`0` = root, `1..=N` = worktree slot),
    /// then sends what waited for the slot to become ready.
    pub(super) fn apply_acp_event(&mut self, slot: usize, event: AcpEvent) {
        if self.slot_accepts_event(slot, &event) {
            self.follow_turn(slot, &event);
            self.chat_attention(slot, &event);
            self.dispatch_acp_event(slot, event);
            self.pump_queue(slot);
        }
    }

    fn dispatch_acp_event(&mut self, slot: usize, event: AcpEvent) {
        match event {
            event @ (AcpEvent::TurnUsage { .. }
            | AcpEvent::Retry { .. }
            | AcpEvent::Steered { .. }) => self.on_turn_event(slot, event),
            event @ (AcpEvent::SessionsSearched { .. } | AcpEvent::SessionRenamed { .. }) => {
                self.on_history_event(slot, event);
            }
            AcpEvent::Models { options, ack, .. } => self.on_slot_models(slot, options, ack),
            // The chat keeps no permission mode: an acknowledgement only ends configuring.
            AcpEvent::Modes { ack, .. } => self.on_slot_configured(slot, ack),
            AcpEvent::CachePolicies { options, ack, .. } => {
                self.on_slot_cache_policies(slot, options, ack);
            }
            AcpEvent::PermissionsUpdated { result: Err(e), .. } => self.on_slot_error(slot, &e),
            AcpEvent::PermissionsUpdated { result: Ok(_), .. } => {}
            AcpEvent::Compaction { active, failed, .. } => self.on_slot(slot, |s| {
                s.compaction(active);
                // A compaction that shortened nothing: what waits, waits for the user.
                if !active {
                    s.queue.compaction_ended(failed);
                }
            }),
            AcpEvent::ContextCompacted { result, .. } => {
                self.on_slot(slot, |s| s.finish_compaction(result));
            }
            AcpEvent::ModelError { message, .. } => self.on_slot_error(slot, &message),
            AcpEvent::Initialized(caps) => self.on_slot_initialized(slot, caps),
            AcpEvent::SessionReady { session_id } => self.on_slot_ready(slot, session_id),
            AcpEvent::AuthenticationRequired(message) => self.require_agent_auth(slot, message),
            AcpEvent::Authenticated => self.resume_after_auth(slot),
            AcpEvent::SessionListError(message) => {
                self.notify(format!("Could not refresh chat history. {message}"), true);
            }
            AcpEvent::SessionsListed {
                sessions,
                unreadable,
            } => self.finish_listing(slot, sessions, unreadable),
            AcpEvent::Checkpoint { bytes, .. } => self.on_slot(slot, |s| {
                s.push_entry(ChatEntry::note(
                    NoteKind::Info,
                    tiny_core::agent::acp::checkpoint_label(bytes),
                ));
            }),
            AcpEvent::Usage { report, .. } => self.on_slot(slot, |s| {
                s.turn.report(&report);
                s.push_entry(ChatEntry::note(NoteKind::Usage, report.label()));
            }),
            AcpEvent::UserChunk { text, .. } => self.on_slot(slot, |s| s.append_user(&text)),
            AcpEvent::AgentChunk { text, .. } => {
                self.on_slot(slot, |s| s.append_markdown(&text, false));
            }
            AcpEvent::Image { bytes, .. } => self.on_slot(slot, |s| s.append_image(bytes)),
            AcpEvent::ThoughtChunk { text, .. } => {
                self.on_slot(slot, |s| s.append_markdown(&text, true));
            }
            AcpEvent::Plan {
                entries, outcome, ..
            } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.update_plan(entries, outcome);
                }
            }
            AcpEvent::ToolCall { update, .. } => self.on_slot_tool(slot, update),
            AcpEvent::PermissionRequest {
                request_id,
                kind,
                title,
                options,
                ..
            } => {
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.request_permission(super::Permission {
                        request_id,
                        kind,
                        title,
                        options,
                        custom_draft: String::new(),
                    });
                }
            }
            AcpEvent::TurnFinished {
                stop_reason, usage, ..
            } => {
                self.close_slot_tools(slot);
                if let Some(mut s) = self.agent.acp.slot_mut(slot) {
                    s.finish_turn(&stop_reason, usage.as_deref());
                    if s.capabilities.can_list_sessions {
                        self.agent.acp.browser.mark_stale(slot);
                    }
                }
            }
            AcpEvent::Error(err) => self.on_slot_error(slot, &err),
            AcpEvent::Exited(detail) => self.on_slot_exit(slot, detail),
        }
    }

    fn on_slot(&mut self, slot: usize, apply: impl FnOnce(&mut super::SlotMut<'_>)) {
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            apply(&mut s);
        }
    }

    fn on_slot_exit(&mut self, slot: usize, detail: Option<String>) {
        self.close_slot_tools(slot);
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            s.settle_plan(crate::agent::chat_plan::PlanOutcome::Interrupted);
            s.settle_replies(super::chat_text::ReplyState::Partial);
            let stopping = *s.phase == AcpPhase::Cancelling;
            s.restore_queue();
            *s.phase = AcpPhase::Idle;
            s.close_permissions();
            *s.client = None;
            *s.models = None;
            *s.cache_policies = None;
            let fallback = if stopping {
                "Agent disconnected before confirming the stop."
            } else {
                ["ACP agent exited", "Worktree ACP agent exited"][usize::from(slot > 0)]
            };
            s.push_entry(ChatEntry::note(
                NoteKind::Error,
                detail.unwrap_or_else(|| fallback.to_owned()),
            ));
        }
    }

    fn finish_listing(&mut self, slot: usize, sessions: Vec<SessionSummary>, unreadable: u64) {
        if unreadable > 0 {
            self.notify(
                format!("Chat history is incomplete. {unreadable} entries could not be read."),
                true,
            );
        }
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            *s.sessions = sessions;
        }
    }

    fn on_slot_ready(&mut self, slot: usize, session_id: String) {
        if slot == 0 {
            self.remember_chat(&session_id);
        }
        let generation = self.agent.acp.connection_id;
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if *s.phase == AcpPhase::LoadingSaved {
            s.close_tool_cards(generation, slot, &mut self.agent.activity);
            s.settle_plan(crate::agent::chat_plan::PlanOutcome::Finished);
            s.settle_replies(super::chat_text::ReplyState::Complete);
        }
        *s.phase = AcpPhase::Idle;
        *s.session_id = Some(session_id);
        if s.capabilities.can_list_sessions
            && let Some(client) = s.client.as_ref()
        {
            let _ = client.list_sessions();
        }
        // What waited for this session goes once the event is applied (`apply_acp_event`).
    }

    pub(in crate::agent) fn on_slot_error(&mut self, slot: usize, err: &str) {
        self.close_slot_tools(slot);
        let notice = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            if *s.phase == AcpPhase::LoadingSaved {
                s.failed_load(err);
                return;
            }
            s.settle_plan(crate::agent::chat_plan::PlanOutcome::Failed);
            s.queue.hold();
            s.settle_replies(super::chat_text::ReplyState::Partial);
            *s.phase = AcpPhase::Idle;
            s.close_permissions();
            s.push_entry(ChatEntry::note(NoteKind::Error, err));
            match &s.sandbox_id {
                Some(sb) => format!("Worktree ACP ({sb}): {err}"),
                None => format!("ACP agent: {err}"),
            }
        };
        self.notify(notice, true);
    }
}
