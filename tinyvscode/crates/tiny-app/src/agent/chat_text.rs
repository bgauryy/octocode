//! Keep large text messages in byte-bounded, UTF-8-safe segments across ACP frames.
use super::{ChatEntry, MAX_ENTRY_BYTES, SlotMut};
use crate::markdown::view::MdView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    User,
    Agent,
    Thought,
}

/// A provider result settles the full answer, including text before an intervening tool or thought.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ReplyState {
    Streaming,
    Complete,
    Partial,
}

impl ChatEntry {
    pub(in crate::agent) fn role(&self) -> Option<Role> {
        match self {
            Self::User(_) => Some(Role::User),
            Self::Agent { .. } => Some(Role::Agent),
            Self::Thought { .. } => Some(Role::Thought),
            Self::Continuation { role, .. } => Some(*role),
            Self::Image(_) | Self::Note { .. } | Self::Tool(_) | Self::Plan { .. } => None,
        }
    }

    pub(in crate::agent) fn text_segment(&self) -> Option<&str> {
        match self {
            Self::User(text)
            | Self::Agent { text, .. }
            | Self::Thought { text, .. }
            | Self::Continuation { text, .. } => Some(text),
            Self::Image(_) | Self::Note { .. } | Self::Tool(_) | Self::Plan { .. } => None,
        }
    }

    pub(in crate::agent) fn reply_state(&self) -> Option<ReplyState> {
        match self {
            Self::Agent { state, .. }
            | Self::Continuation {
                role: Role::Agent,
                state,
                ..
            } => Some(*state),
            _ => None,
        }
    }

    fn append(&mut self, chunk: &str, revision: u64) -> usize {
        let text = match self {
            Self::User(text) | Self::Continuation { text, .. } => text,
            Self::Agent { rev, text, .. } | Self::Thought { rev, text, .. } => {
                *rev = revision;
                text
            }
            Self::Image(_) | Self::Note { .. } | Self::Tool(_) | Self::Plan { .. } => return 0,
        };
        let n = chunk.floor_char_boundary((MAX_ENTRY_BYTES - text.len()).min(chunk.len()));
        text.push_str(&chunk[..n]);
        n
    }
}

impl SlotMut<'_> {
    pub(in crate::agent) fn settle_replies(&mut self, settled: ReplyState) {
        for entry in self.entries.iter_mut() {
            match entry {
                ChatEntry::Agent { state, .. }
                | ChatEntry::Continuation {
                    role: Role::Agent,
                    state,
                    ..
                } if *state == ReplyState::Streaming => *state = settled,
                _ => {}
            }
        }
    }

    pub(in crate::agent) fn start_user(&mut self, chunk: &str) {
        self.push_entry(ChatEntry::User(String::new()));
        self.append_user(chunk);
    }

    pub(in crate::agent) fn append_user(&mut self, chunk: &str) {
        self.settle_plan(super::super::chat_plan::PlanOutcome::Finished);
        self.append_text(Role::User, chunk);
    }

    pub(in crate::agent) fn append_markdown(&mut self, chunk: &str, thought: bool) {
        self.append_text(if thought { Role::Thought } else { Role::Agent }, chunk);
    }

    fn append_text(&mut self, role: Role, mut chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        *self.next_rev = self.next_rev.wrapping_add(1).max(1);
        let rev = *self.next_rev;
        if let Some(last) = self.entries.last_mut().filter(|entry| {
            entry.role() == Some(role)
                && entry
                    .reply_state()
                    .is_none_or(|s| s == ReplyState::Streaming)
        }) {
            chunk = &chunk[last.append(chunk, rev)..];
        } else {
            let first = chunk.floor_char_boundary(MAX_ENTRY_BYTES.min(chunk.len()));
            let (head, tail) = chunk.split_at(first);
            let text = head.to_owned();
            let entry = match role {
                Role::User => ChatEntry::User(text),
                Role::Thought => ChatEntry::Thought {
                    rev,
                    text,
                    view: MdView::default(),
                },
                Role::Agent => ChatEntry::Agent {
                    state: ReplyState::Streaming,
                    rev,
                    text,
                    view: MdView::default(),
                },
            };
            self.push_entry(entry);
            chunk = tail;
        }
        while !chunk.is_empty() {
            let (head, tail) =
                chunk.split_at(chunk.floor_char_boundary(MAX_ENTRY_BYTES.min(chunk.len())));
            self.push_entry(ChatEntry::Continuation {
                state: ReplyState::Streaming,
                role,
                text: head.to_owned(),
            });
            chunk = tail;
        }
    }
}

const MAX_PENDING_ACP_EVENTS: usize = 1_024;

impl super::AcpSession {
    /// Queues an `AcpEvent` while this session is parked/inactive, coalescing consecutive text
    /// delta chunks in place and capping backlog length without dropping control/turn events.
    pub(crate) fn push_pending_event(&mut self, event: tiny_core::agent::acp::AcpEvent) {
        use tiny_core::agent::acp::AcpEvent;
        let merged = match (self.pending_events.back_mut(), &event) {
            (
                Some(AcpEvent::AgentChunk {
                    session_id: prev_sid,
                    text: prev_text,
                }),
                AcpEvent::AgentChunk { session_id, text },
            )
            | (
                Some(AcpEvent::ThoughtChunk {
                    session_id: prev_sid,
                    text: prev_text,
                }),
                AcpEvent::ThoughtChunk { session_id, text },
            )
            | (
                Some(AcpEvent::UserChunk {
                    session_id: prev_sid,
                    text: prev_text,
                }),
                AcpEvent::UserChunk { session_id, text },
            ) if prev_sid == session_id
                && prev_text.len().saturating_add(text.len()) <= MAX_ENTRY_BYTES =>
            {
                prev_text.push_str(text);
                true
            }
            _ => false,
        };
        if merged {
            return;
        }
        if self.pending_events.len() >= MAX_PENDING_ACP_EVENTS
            && let Some(drop_idx) = self.pending_events.iter().position(|ev| {
                matches!(
                    ev,
                    AcpEvent::AgentChunk { .. }
                        | AcpEvent::ThoughtChunk { .. }
                        | AcpEvent::UserChunk { .. }
                )
            })
        {
            self.pending_events.remove(drop_idx);
        }
        self.pending_events.push_back(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::acp::AcpSession;

    #[test]
    fn evicting_history_preserves_the_identity_of_retained_entries() {
        let mut session = AcpSession::default();
        let mut slot = session.slot_mut(0).unwrap();
        let limit = super::super::MAX_CHAT_ENTRIES;
        for idx in 0..limit + 20 {
            slot.start_user(&idx.to_string());
        }
        assert_eq!(slot.entries.len(), limit);
        assert_eq!(*slot.omitted_entries, 20);
        assert_eq!(slot.entries[0].text_segment(), Some("20"));
    }

    #[test]
    fn large_single_and_fragmented_replies_keep_the_same_bounded_segments() {
        let text = format!("{}🦀tail", "x".repeat(MAX_ENTRY_BYTES - 1));
        for fragments in [vec![text.as_str()], vec![&text[..10], &text[10..]]] {
            let mut session = AcpSession::default();
            let mut slot = session.slot_mut(0).unwrap();
            for fragment in fragments {
                slot.append_markdown(fragment, false);
            }
            assert_eq!(slot.entries.len(), 2);
            assert!(matches!(slot.entries[0], ChatEntry::Agent { .. }));
            assert!(matches!(
                slot.entries[1],
                ChatEntry::Continuation {
                    role: Role::Agent,
                    ..
                }
            ));
            let chunks: Vec<_> = slot
                .entries
                .iter()
                .filter_map(ChatEntry::text_segment)
                .collect();
            assert!(chunks.iter().all(|s| s.len() <= MAX_ENTRY_BYTES));
            assert_eq!(chunks.concat(), text);
            slot.start_user(&text);
            slot.start_user("a different message");
            assert_eq!(slot.entries.len(), 5);
            assert!(matches!(&slot.entries[4], ChatEntry::User(s) if s == "a different message"));
        }
    }
}
