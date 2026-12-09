//! Coalesce streamed text and tool updates in a single bounded conversation.
use super::{ChatEntry, MAX_CHAT_ENTRIES, SlotMut};
use tiny_core::agent::acp::ToolUpdate;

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
        if reason == "cancelled" {
            self.push_entry(ChatEntry::Note("Stopped.".to_owned()));
        }
        self.close_permissions();
        *self.phase = super::AcpPhase::Idle;
        if let Some(usage) = usage {
            self.push_entry(ChatEntry::Note(usage.label()));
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
            self.push_entry(ChatEntry::Note(note.into()));
        }
    }

    pub(in crate::agent) fn finish_compaction(
        &mut self,
        result: Result<serde_json::Value, String>,
    ) {
        *self.phase = super::AcpPhase::Idle;
        let note = match result {
            Ok(value) if value["compacted"] == true => tiny_core::agent::acp::checkpoint_label(
                value["beforeBytes"]
                    .as_u64()
                    .zip(value["afterBytes"].as_u64()),
            ),
            Ok(_) => "There is no earlier context to shorten with this summary.".to_owned(),
            Err(message) => message,
        };
        self.push_entry(ChatEntry::Note(note));
    }

    pub(in crate::agent) fn restore_submitted(&mut self) {
        if let Some(mut queued) = self.submitted.take() {
            if !self.draft.is_empty() {
                queued.push_str("\n\n");
                queued.push_str(self.draft);
            }
            *self.draft = queued;
        }
    }

    pub(in crate::agent) fn failed_load(&mut self, error: &str) {
        self.restore_submitted();
        if let Some(context) = &mut self.context {
            context.switch(self.session_id.as_deref(), None);
        }
        if let Some(id) = self.session_id.take()
            && !self.draft.is_empty()
        {
            self.drafts.insert(id, self.draft.clone());
        }
        *self.models = None;
        *self.modes = None;
        *self.cache_policies = None;
        *self.phase = super::AcpPhase::Idle;
        self.close_permissions();
        self.entries.clear();
        *self.omitted_entries = 0;
        self.push_entry(ChatEntry::Note(format!(
            "Could not reopen this chat. Choose a session or start a new chat. {error}"
        )));
    }

    pub(in crate::agent) fn switch_draft(&mut self, next: Option<&str>) {
        if let Some(context) = &mut self.context {
            context.switch(self.session_id.as_deref(), next);
        }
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
            self.push_entry(ChatEntry::Note(
                "Image preview unavailable for this format or size.".into(),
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
                *entry = ChatEntry::Note("Earlier image is outside the preview budget.".into());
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
