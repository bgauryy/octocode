//! Coalesce streamed text and tool updates in a single bounded conversation.
use super::{ChatEntry, MAX_CHAT_ENTRIES, SlotMut};
use tiny_core::agent::acp::ToolUpdate;

/// What a transcript note reports, so the transcript can style it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoteKind {
    Info,
    Usage,
    Stopped,
    Interrupted,
    Error,
}

impl ChatEntry {
    pub(crate) fn note(kind: NoteKind, text: impl Into<String>) -> Self {
        Self::Note {
            kind,
            text: text.into(),
        }
    }
}

fn activity_id(generation: u64, slot: usize, session: Option<&str>, tool: &str) -> String {
    serde_json::json!(["acp", generation, slot, session, tool]).to_string()
}

impl SlotMut<'_> {
    pub(in crate::agent) fn request_permission(&mut self, request: super::Permission) {
        if *self.phase == super::AcpPhase::Cancelling {
            if let Some(client) = self.client.as_ref() {
                let _ = client.answer_permission(request.request_id, None);
            }
        } else if !self
            .pending
            .iter()
            .any(|r| r.request_id == request.request_id)
        {
            self.pending.push(request);
        }
    }

    pub(in crate::agent) fn finish_turn(
        &mut self,
        reason: &str,
        usage: Option<&tiny_core::agent::usage::TurnUsage>,
    ) {
        use crate::agent::chat_plan::PlanOutcome;
        self.settle_plan(match reason {
            "end_turn" | "stop_sequence" => PlanOutcome::Finished,
            "cancelled" => PlanOutcome::Stopped,
            _ => PlanOutcome::Interrupted,
        });
        self.settle_replies(if matches!(reason, "end_turn" | "stop_sequence") {
            super::chat_text::ReplyState::Complete
        } else {
            super::chat_text::ReplyState::Partial
        });
        match reason {
            "end_turn" | "stop_sequence" => {}
            "cancelled" => {
                self.push_entry(ChatEntry::note(NoteKind::Stopped, "Stopped."));
                self.queue.stopped();
            }
            _ => {
                self.push_entry(ChatEntry::note(NoteKind::Interrupted, interrupted(reason)));
                self.queue.hold();
            }
        }
        self.close_permissions();
        self.compaction(false);
        *self.phase = super::AcpPhase::Idle;
        if let Some(usage) = usage {
            self.turn.report(usage);
            self.push_entry(ChatEntry::note(NoteKind::Usage, usage.label()));
        }
    }

    pub(in crate::agent) fn close_tool_cards(
        &mut self,
        generation: u64,
        slot: usize,
        activity: &mut tiny_core::agent::event::ActivityLog,
    ) {
        use tiny_core::agent::event::Outcome;
        let replaying_history = *self.phase == super::AcpPhase::LoadingSaved;
        for entry in self
            .entries
            .iter_mut()
            .rev()
            .take_while(|e| replaying_history || e.role() != Some(super::chat_text::Role::User))
        {
            if let ChatEntry::Tool(tool) = entry
                && tool.outcome == Outcome::Running
            {
                tool.outcome = Outcome::Unconfirmed;
                activity.mark_unconfirmed(&activity_id(
                    generation,
                    slot,
                    self.session_id.as_deref(),
                    &tool.id,
                ));
            }
        }
    }

    pub(in crate::agent) fn close_permissions(&mut self) {
        for request in std::mem::take(self.pending) {
            if let Some(client) = self.client.as_ref() {
                let _ = client.answer_permission(request.request_id, None);
            }
            let note = match request.kind {
                tiny_core::agent::acp::PromptKind::Question => "Question dismissed",
                tiny_core::agent::acp::PromptKind::Permission => "Permission request closed",
            };
            self.push_entry(ChatEntry::note(NoteKind::Info, note));
        }
    }

    pub(in crate::agent) fn finish_compaction(
        &mut self,
        result: Result<serde_json::Value, String>,
    ) {
        *self.phase = super::AcpPhase::Idle;
        let (kind, note) = match result {
            Ok(value) if value["compacted"] == true => (
                NoteKind::Info,
                tiny_core::agent::acp::checkpoint_label(
                    value["beforeBytes"]
                        .as_u64()
                        .zip(value["afterBytes"].as_u64()),
                ),
            ),
            Ok(_) => (
                NoteKind::Info,
                "There is no earlier context to shorten with this summary.".to_owned(),
            ),
            Err(message) => {
                self.queue.hold();
                (NoteKind::Error, message)
            }
        };
        // The agent's checkpoint update may already have shown this receipt.
        let shown =
            matches!(self.entries.last(), Some(ChatEntry::Note { text, .. }) if *text == note);
        if !shown {
            self.push_entry(ChatEntry::note(kind, note));
        }
    }

    pub(in crate::agent) fn failed_load(&mut self, error: &str) {
        self.restore_queue();
        if let Some(context) = &mut self.context {
            context.switch(self.session_id.as_deref(), None);
        }
        if let Some(id) = self.session_id.take()
            && !self.draft.is_empty()
        {
            self.drafts.insert(id, self.draft.clone());
        }
        *self.models = None;
        *self.cache_policies = None;
        *self.phase = super::AcpPhase::Idle;
        self.close_permissions();
        self.entries.clear();
        *self.omitted_entries = 0;
        self.push_entry(ChatEntry::note(
            NoteKind::Error,
            format!("Could not reopen this chat. Choose a session or start a new chat. {error}"),
        ));
    }

    pub(in crate::agent) fn switch_draft(&mut self, next: Option<&str>) {
        if let Some(context) = &mut self.context {
            context.switch(self.session_id.as_deref(), next);
        }
        self.queue.park(self.session_id.as_deref(), next);
        self.turn.reset();
        let draft = std::mem::take(self.draft);
        if let Some(old) = self.session_id.as_ref() {
            if draft.is_empty() {
                self.drafts.remove(old);
            } else {
                self.drafts.insert(old.clone(), draft);
            }
        }
        if let Some(saved) = next.and_then(|id| self.drafts.remove(id)) {
            *self.draft = saved;
        }
    }

    pub(in crate::agent) fn append_image(&mut self, bytes: Option<std::sync::Arc<[u8]>>) {
        let Some(bytes) = bytes else {
            self.push_entry(ChatEntry::note(
                NoteKind::Info,
                "Image preview unavailable for this format or size.",
            ));
            return;
        };
        let mut used: usize = self
            .entries
            .iter()
            .filter_map(|e| match e {
                ChatEntry::Image(image) => Some(image.encoded_bytes()),
                _ => None,
            })
            .sum();
        for entry in &mut *self.entries {
            if used.saturating_add(bytes.len()) <= crate::terminal::image::MAX_IMAGE_STORE_BYTES {
                break;
            }
            if let ChatEntry::Image(image) = entry {
                used -= image.encoded_bytes();
                *entry = ChatEntry::note(
                    NoteKind::Info,
                    "Earlier image is outside the preview budget.",
                );
            }
        }
        self.push_entry(ChatEntry::Image(crate::markdown::chat::Picture::inline(
            bytes,
        )));
    }

    pub(in crate::agent) fn push_entry(&mut self, entry: ChatEntry) {
        if self.entries.len() >= MAX_CHAT_ENTRIES {
            let excess = self.entries.len() + 1 - MAX_CHAT_ENTRIES;
            self.entries.drain(0..excess);
            *self.omitted_entries = self.omitted_entries.saturating_add(excess);
        }
        self.entries.push(entry);
    }

    pub(in crate::agent) fn merge_tool(
        &mut self,
        mut update: ToolUpdate,
        generation: u64,
        slot: usize,
    ) -> tiny_core::agent::event::AgentEvent {
        if let Some(ChatEntry::Tool(existing)) = self
            .entries
            .iter_mut()
            .rev()
            .take_while(|e| e.role() != Some(super::chat_text::Role::User))
            .find(|e| matches!(e, ChatEntry::Tool(t) if t.id == update.id))
        {
            update.inherit(existing);
            existing.clone_from(&update);
        } else {
            if update.title.is_empty() {
                update.title = "Tool".into();
            }
            self.push_entry(ChatEntry::Tool(update.clone()));
        }
        // ACP tool IDs are local to a session and different providers can return the same ID.
        let id = activity_id(generation, slot, self.session_id.as_deref(), &update.id);
        let name = self.capabilities.agent_name.as_str();
        let name = if name.is_empty() { "acp" } else { name };
        let source = self
            .sandbox_id
            .as_ref()
            .map_or_else(|| name.to_owned(), |sb| format!("{name} [{sb}]"));
        let mut event =
            tiny_core::agent::event::AgentEvent::now(id, source, update.title, update.outcome);
        if let Some((path, line)) = update.locations.first() {
            event = event.with_target(
                crate::agent::bridge::shown(std::path::Path::new(path)),
                *line,
                update.has_diff,
            );
        }
        event
    }
}

/// The note for a turn that ended before the agent finished it.
fn interrupted(reason: &str) -> String {
    match reason {
        "max_tokens" => "The response reached its length limit.".to_owned(),
        "max_turn_requests" => "The turn reached its request limit.".to_owned(),
        "refusal" => "The model declined to continue.".to_owned(),
        other => format!("The turn ended early ({other})."),
    }
}

impl crate::app::App {
    pub(super) fn close_slot_tools(&mut self, slot: usize) {
        let generation = self.agent.acp.connection_id;
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            s.close_tool_cards(generation, slot, &mut self.agent.activity);
        }
    }

    pub(super) fn on_slot_tool(&mut self, slot: usize, update: ToolUpdate) {
        let generation = self.agent.acp.connection_id;
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            self.agent
                .activity
                .upsert(s.merge_tool(update, generation, slot));
        }
    }
}
