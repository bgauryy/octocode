//! Messages sent while a chat is busy, starting, configuring or compacting wait here, in order,
//! for each chat session. UI-free: the composer draws it and the slot drains it.
//!
//! Rules:
//! - A message waits when the slot is not idle, or when earlier messages still wait.
//! - After a turn ends normally the queue drains on its own: every waiting message up to the
//!   next slash command goes as one prompt, joined with blank lines.
//! - A slash command (`/compact`, `/fork`, a skill) always goes alone, never joined.
//! - After a stop or an error the queue is held: it stays visible and sends nothing until
//!   the user resumes it, except that **Send now** stops the turn and then sends.
//! - Each session keeps its own queue, as it keeps its own draft.
use std::collections::{HashMap, VecDeque};

/// The most messages one chat holds; the next one is refused with a notice.
pub(crate) const MAX_QUEUED: usize = 32;
const SEPARATOR: &str = "\n\n";

/// A message that goes alone: a slash command or a skill must start its prompt.
pub(crate) fn runs_alone(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

/// Put `text` back at the start of `draft`, keeping whatever the user typed since.
pub(crate) fn prepend(draft: &mut String, text: &str) {
    if draft.trim().is_empty() {
        text.clone_into(draft);
    } else {
        *draft = format!("{text}{SEPARATOR}{draft}");
    }
}

#[derive(Debug, Default)]
struct Pending {
    items: VecDeque<String>,
    held: bool,
}

/// The waiting messages of the open session, and the parked queues of the others.
#[derive(Debug, Default)]
pub(crate) struct PromptQueue {
    live: Pending,
    /// **Send now** asked to stop the turn: the stop that follows does not hold the queue.
    expedite: bool,
    /// The agent compacts in the middle of a turn: the turn, not the queue, continues after.
    compacting_turn: bool,
    parked: HashMap<String, Pending>,
}

/// The queue already holds [`MAX_QUEUED`] messages.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Full;

impl PromptQueue {
    pub(crate) fn len(&self) -> usize {
        self.live.items.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.items.is_empty()
    }

    /// Whether a stop or an error paused automatic sending.
    pub(crate) fn is_held(&self) -> bool {
        self.live.held && !self.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &str> {
        self.live.items.iter().map(String::as_str)
    }

    /// Adds a message at the end and returns the new length. Blank text is ignored.
    pub(crate) fn push(&mut self, text: &str) -> Result<usize, Full> {
        let text = text.trim();
        if !text.is_empty() {
            if self.len() >= MAX_QUEUED {
                return Err(Full);
            }
            self.live.items.push_back(text.to_owned());
        }
        Ok(self.len())
    }

    /// Returns a batch that could not be handed to the agent to the front, in its place.
    pub(crate) fn requeue_front(&mut self, text: String) {
        self.live.items.push_front(text);
    }

    pub(crate) fn remove(&mut self, index: usize) -> Option<String> {
        let removed = self.live.items.remove(index);
        if self.is_empty() {
            self.live.held = false;
        }
        removed
    }

    /// Pulls one message back into the draft for editing.
    pub(crate) fn edit(&mut self, index: usize, draft: &mut String) -> bool {
        self.remove(index).is_some_and(|text| {
            prepend(draft, &text);
            true
        })
    }

    /// Moves a message to the front and lifts the hold; the caller stops a running turn.
    pub(crate) fn send_now(&mut self, index: usize) {
        if let Some(text) = self.live.items.remove(index) {
            self.live.items.push_front(text);
            self.live.held = false;
            self.expedite = true;
        }
    }

    pub(crate) fn resume(&mut self) {
        self.live.held = false;
    }

    /// An error: keep the messages and wait for the user.
    pub(crate) fn hold(&mut self) {
        self.expedite = false;
        self.live.held = !self.is_empty();
    }

    /// A stopped turn holds the queue unless **Send now** asked for the stop.
    pub(crate) fn stopped(&mut self) {
        if std::mem::take(&mut self.expedite) {
            self.live.held = false;
        } else {
            self.hold();
        }
    }

    /// The next prompt to send: a slash command alone, or every message before the next one,
    /// joined. `None` while held or empty.
    pub(crate) fn next_batch(&mut self) -> Option<String> {
        if self.live.held {
            return None;
        }
        let first = self.live.items.pop_front()?;
        self.expedite = false;
        if runs_alone(&first) {
            return Some(first);
        }
        let mut batch = first;
        while self
            .live
            .items
            .front()
            .is_some_and(|next| !runs_alone(next))
        {
            let next = self.live.items.pop_front().unwrap_or_default();
            batch.push_str(SEPARATOR);
            batch.push_str(&next);
        }
        Some(batch)
    }

    /// Moves every waiting message back into the draft, before what the user typed since.
    /// Used when the chat they were meant for is gone.
    pub(crate) fn restore_into(&mut self, draft: &mut String) {
        let waiting: Vec<String> = std::mem::take(&mut self.live).items.into();
        self.expedite = false;
        if !waiting.is_empty() {
            prepend(draft, &waiting.join(SEPARATOR));
        }
    }

    /// Parks the open session's queue under `current` and opens the one parked for `next`.
    /// A chat without a session id keeps no queue, as it keeps no draft.
    pub(crate) fn park(&mut self, current: Option<&str>, next: Option<&str>) {
        let live = std::mem::take(&mut self.live);
        self.expedite = false;
        if let Some(id) = current {
            if live.items.is_empty() {
                self.parked.remove(id);
            } else {
                self.parked.insert(id.to_owned(), live);
            }
        }
        if let Some(saved) = next.and_then(|id| self.parked.remove(id)) {
            self.live = saved;
        }
    }
}

impl super::SlotMut<'_> {
    /// The agent starts (`active`) or ends compacting. The chat locks meanwhile: messages
    /// wait. A compaction inside a turn returns to that turn; one between turns returns to
    /// idle, and the queue then drains.
    pub(in crate::agent) fn compaction(&mut self, active: bool) {
        use super::AcpPhase::{Busy, Compacting, Idle};
        match (active, *self.phase) {
            (true, Busy | Idle) => {
                self.queue.compacting_turn = *self.phase == Busy;
                *self.phase = Compacting;
            }
            (false, Compacting) => {
                let turn = std::mem::take(&mut self.queue.compacting_turn);
                *self.phase = if turn { Busy } else { Idle };
            }
            _ => {}
        }
    }

    /// A compaction the user asked for (`/compact`) runs between turns.
    pub(in crate::agent) fn compact_between_turns(&mut self) {
        self.queue.compacting_turn = false;
        *self.phase = super::AcpPhase::Compacting;
    }

    /// Connected, in a session and between turns: a prompt can go now.
    pub(in crate::agent) fn is_ready(&self) -> bool {
        *self.phase == super::AcpPhase::Idle && self.client.is_some() && self.session_id.is_some()
    }

    /// Returns the waiting messages to the draft when their chat cannot take them.
    pub(in crate::agent) fn restore_queue(&mut self) {
        self.queue.restore_into(self.draft);
    }
}

impl super::AcpSession {
    /// The queue of slot `slot`, without borrowing the rest of the slot.
    pub(in crate::agent) fn queue_of(&self, slot: usize) -> Option<&PromptQueue> {
        if slot == 0 {
            Some(&self.queue)
        } else {
            self.worktree_slots.get(slot - 1).map(|s| &s.queue)
        }
    }
}

#[cfg(test)]
#[path = "queue/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue/compaction_tests.rs"]
mod compaction_tests;
#[cfg(test)]
#[path = "queue/flow_tests.rs"]
mod flow_tests;
