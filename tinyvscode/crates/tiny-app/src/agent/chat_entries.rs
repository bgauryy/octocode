//! Coalesce streamed text and tool updates in a single bounded conversation.
use super::{ChatEntry, MAX_CHAT_ENTRIES, MAX_ENTRY_BYTES, SlotMut};
use crate::markdown::view::MdView;
use tiny_agent::acp::ToolUpdate;

impl SlotMut<'_> {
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
            .find(|e| matches!(e, ChatEntry::Tool(t) if t.id == update.id))
        {
            if update.title.is_empty() {
                update.title.clone_from(&existing.title);
            }
            if update.locations.is_empty() {
                update.locations.clone_from(&existing.locations);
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
        let id =
            serde_json::json!(["acp", generation, slot, self.session_id, update.id]).to_string();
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
