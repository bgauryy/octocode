//! Coalesce streamed text and tool updates in a single bounded conversation.
use super::{ChatEntry, MAX_CHAT_ENTRIES, MAX_ENTRY_BYTES, SlotMut};
use crate::markdown::view::MdView;
use tiny_agent::acp::ToolUpdate;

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
        cache_read: Option<(u64, u64, u64)>,
    ) {
        if reason == "cancelled" {
            self.push_entry(ChatEntry::Note("Stopped.".to_owned()));
        }
        self.close_permissions();
        *self.phase = super::AcpPhase::Idle;
        if let Some((tokens, reports, responses)) = cache_read {
            let mut note = format!("{tokens} input tokens read from cache");
            if reports < responses {
                use std::fmt::Write as _;
                let _ = write!(note, " · {reports} of {responses} responses reported");
            }
            self.push_entry(ChatEntry::Note(note));
        }
    }

    pub(in crate::agent) fn close_tool_cards(
        &mut self,
        generation: u64,
        slot: usize,
        activity: &mut tiny_agent::event::ActivityLog,
    ) {
        use tiny_agent::event::Outcome;
        for entry in self
            .entries
            .iter_mut()
            .rev()
            .take_while(|e| !matches!(e, ChatEntry::User(_)))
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
            self.push_entry(ChatEntry::Note(format!(
                "{} · Request closed",
                request.title
            )));
        }
    }

    pub(in crate::agent) fn finish_compaction(
        &mut self,
        result: Result<serde_json::Value, String>,
    ) {
        *self.phase = super::AcpPhase::Idle;
        let note = match result {
            Ok(value) if value["compacted"] == true => format!(
                "Model context reduced from {} to {} bytes.",
                value["beforeBytes"], value["afterBytes"]
            ),
            Ok(_) => "There is no earlier context to shorten with this summary.".to_owned(),
            Err(message) => message,
        };
        self.push_entry(ChatEntry::Note(note));
    }

    pub(in crate::agent) fn failed_load(&mut self, error: &str) {
        if let Some(mut queued) = self.submitted.take() {
            if !self.draft.is_empty() {
                queued.push_str("\n\n");
                queued.push_str(self.draft);
            }
            *self.draft = queued;
        }
        if let Some(id) = self.session_id.take()
            && !self.draft.is_empty()
        {
            self.drafts.insert(id, self.draft.clone());
        }
        *self.models = None;
        *self.phase = super::AcpPhase::Idle;
        self.close_permissions();
        self.entries.clear();
        self.push_entry(ChatEntry::Note(format!(
            "Could not reopen this chat. Choose a session or start a new chat. {error}"
        )));
    }

    pub(in crate::agent) fn switch_draft(&mut self, next: Option<&str>) {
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

    pub(in crate::agent) fn push_entry(&mut self, entry: ChatEntry) {
        if self.entries.len() >= MAX_CHAT_ENTRIES {
            let excess = self.entries.len() + 1 - MAX_CHAT_ENTRIES;
            self.entries.drain(0..excess);
        }
        self.entries.push(entry);
    }

    pub(in crate::agent) fn append_user(&mut self, chunk: &str) {
        if let Some(ChatEntry::User(prev)) = self.entries.last_mut()
            && prev.len() + chunk.len() <= MAX_ENTRY_BYTES
        {
            prev.push_str(chunk);
        } else {
            self.push_entry(ChatEntry::User(chunk.to_owned()));
        }
    }

    pub(in crate::agent) fn append_markdown(&mut self, chunk: &str, thought: bool) {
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

    pub(in crate::agent) fn merge_tool(
        &mut self,
        mut update: ToolUpdate,
        generation: u64,
        slot: usize,
    ) -> tiny_agent::event::AgentEvent {
        if let Some(ChatEntry::Tool(existing)) = self
            .entries
            .iter_mut()
            .rev()
            .take_while(|e| !matches!(e, ChatEntry::User(_)))
            .find(|e| matches!(e, ChatEntry::Tool(t) if t.id == update.id))
        {
            if update.title.is_empty() {
                update.title.clone_from(&existing.title);
            }
            if update.locations.is_empty() {
                update.locations.clone_from(&existing.locations);
            }
            if update.output.is_none() {
                update.output.clone_from(&existing.output);
            }
            update.has_diff |= existing.has_diff;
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
            tiny_agent::event::AgentEvent::now(id, source, update.title, update.outcome);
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
