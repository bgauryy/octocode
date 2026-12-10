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
//! - A message carries the draft's attachments as they were when it was queued; a joined
//!   batch carries all of them, one per label, up to [`MAX_ATTACHMENTS`].
use std::collections::{HashMap, VecDeque};

use crate::agent::editor_context::MAX_ATTACHMENTS;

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

/// The attachments a message carries, snapshotted from the draft's chips when it was queued.
pub(crate) type Attachments = Vec<crate::agent::editor_context::Attachment>;

/// One waiting message and what it carries.
pub(crate) struct Queued {
    pub(crate) text: String,
    pub(crate) attachments: Attachments,
}

impl Queued {
    #[cfg(any(test, feature = "scripted"))]
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    /// Appends `next` to this batch. Its attachments join those already here, one per label;
    /// `false` (and no change) when together they would pass [`MAX_ATTACHMENTS`].
    fn absorb(&mut self, next: &mut Option<Self>) -> bool {
        let Some(more) = next.as_ref() else {
            return false;
        };
        let new = more
            .attachments
            .iter()
            .filter(|a| !self.attachments.iter().any(|b| b.label() == a.label()))
            .count();
        if self.attachments.len() + new > MAX_ATTACHMENTS {
            return false;
        }
        let Some(more) = next.take() else {
            return false;
        };
        self.text.push_str(SEPARATOR);
        self.text.push_str(&more.text);
        for attachment in more.attachments {
            if !self
                .attachments
                .iter()
                .any(|b| b.label() == attachment.label())
            {
                self.attachments.push(attachment);
            }
        }
        true
    }
}

#[derive(Default)]
struct Pending {
    items: VecDeque<Queued>,
    held: bool,
    /// A compaction failed: every message, also one queued later, waits for Resume or for a
    /// compaction that works.
    compaction_failed: bool,
    /// The last prompt that reached the agent, for Up in an empty draft.
    last_sent: Option<Queued>,
}

/// The waiting messages of the open session, and the parked queues of the others.
#[derive(Default)]
pub(crate) struct PromptQueue {
    live: Pending,
    /// **Send now** asked to stop the turn: the stop that follows does not hold the queue.
    expedite: bool,
    /// The agent compacts in the middle of a turn: the turn, not the queue, continues after.
    compacting_turn: bool,
    parked: HashMap<String, Pending>,
}

impl PromptQueue {
    pub(crate) fn len(&self) -> usize {
        self.live.items.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.items.is_empty()
    }

    /// Whether a stop, an error or a failed compaction paused automatic sending.
    pub(crate) fn is_held(&self) -> bool {
        (self.live.held || self.live.compaction_failed) && !self.is_empty()
    }

    /// Whether the pause comes from a failed compaction.
    pub(crate) fn compaction_failed(&self) -> bool {
        self.live.compaction_failed
    }

    /// A compaction ended: a failure pauses the queue until Resume, even for messages queued
    /// after it; a compaction that worked lifts that pause.
    pub(crate) fn compaction_ended(&mut self, failed: bool) {
        self.live.compaction_failed = failed;
        if failed {
            self.hold();
        }
    }

    /// Each waiting message's text and how many attachments it carries.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, usize)> {
        self.live
            .items
            .iter()
            .map(|queued| (queued.text.as_str(), queued.attachments.len()))
    }

    /// Adds a message at the end and returns the new length. Blank text without attachments
    /// is ignored; a full queue gives the message back.
    pub(crate) fn push(&mut self, mut queued: Queued) -> Result<usize, Queued> {
        let end = queued.text.trim_end().len();
        queued.text.truncate(end);
        let start = queued.text.len() - queued.text.trim_start().len();
        queued.text.drain(..start);
        if queued.text.is_empty() && queued.attachments.is_empty() {
            return Ok(self.len());
        }
        if self.len() >= MAX_QUEUED {
            return Err(queued);
        }
        self.live.items.push_back(queued);
        Ok(self.len())
    }

    /// Returns a batch that could not be handed to the agent to the front, in its place.
    pub(crate) fn requeue_front(&mut self, queued: Queued) {
        self.live.items.push_front(queued);
    }

    pub(crate) fn remove(&mut self, index: usize) -> Option<Queued> {
        let removed = self.live.items.remove(index);
        if self.is_empty() {
            self.live.held = false;
        }
        removed
    }

    /// Pulls one message back into the draft for editing; its attachments go back with it.
    pub(crate) fn edit(&mut self, index: usize, draft: &mut String) -> Option<Attachments> {
        self.remove(index).map(|queued| {
            prepend(draft, &queued.text);
            queued.attachments
        })
    }

    /// Remembers what reached the agent, with its attachments, for Up and for Retry.
    pub(crate) fn sent(&mut self, message: Queued) {
        self.live.last_sent = Some(message);
    }

    /// Takes the last message that reached the agent, to send it again.
    pub(crate) fn take_last_sent(&mut self) -> Option<Queued> {
        self.live.last_sent.take()
    }

    /// Up in an empty draft: the last waiting message comes back for editing, or else the
    /// last one sent is offered again.
    pub(crate) fn recall(&mut self, draft: &mut String) -> Option<Attachments> {
        if let Some(last) = self.len().checked_sub(1) {
            return self.edit(last, draft);
        }
        let text = self.live.last_sent.as_ref()?.text.clone();
        *draft = text;
        Some(Vec::new())
    }

    /// Moves a message to the front and lifts the hold; the caller stops a running turn.
    pub(crate) fn send_now(&mut self, index: usize) {
        if let Some(queued) = self.live.items.remove(index) {
            self.live.items.push_front(queued);
            self.live.held = false;
            self.live.compaction_failed = false;
            self.expedite = true;
        }
    }

    /// Takes the first message to hand to the running turn instead of stopping it.
    pub(crate) fn take_for_steer(&mut self) -> Option<Queued> {
        self.expedite = false;
        let front = self.live.items.pop_front();
        if self.is_empty() {
            self.live.held = false;
        }
        front
    }

    pub(crate) fn resume(&mut self) {
        self.live.held = false;
        self.live.compaction_failed = false;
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
    /// joined, with their attachments merged. A message whose attachments would not fit in
    /// the batch starts the next one. `None` while held or empty.
    pub(crate) fn next_batch(&mut self) -> Option<Queued> {
        if self.live.held || self.live.compaction_failed {
            return None;
        }
        let mut batch = self.live.items.pop_front()?;
        self.expedite = false;
        if runs_alone(&batch.text) {
            return Some(batch);
        }
        loop {
            let mut next = self.live.items.pop_front_if(|next| !runs_alone(&next.text));
            if !batch.absorb(&mut next) {
                if let Some(next) = next {
                    self.live.items.push_front(next);
                }
                return Some(batch);
            }
        }
    }

    /// Moves every waiting message back into the draft, before what the user typed since, and
    /// returns their attachments. Used when the chat they were meant for is gone.
    pub(crate) fn restore_into(&mut self, draft: &mut String) -> Attachments {
        let waiting: Vec<Queued> = std::mem::take(&mut self.live).items.into();
        self.expedite = false;
        let texts: Vec<&str> = waiting
            .iter()
            .map(|q| q.text.as_str())
            .filter(|t| !t.is_empty())
            .collect();
        if !texts.is_empty() {
            prepend(draft, &texts.join(SEPARATOR));
        }
        waiting.into_iter().flat_map(|q| q.attachments).collect()
    }

    /// How many messages wait in each parked session's queue.
    pub(crate) fn parked_waiting(&self) -> impl Iterator<Item = (&str, usize)> {
        self.parked
            .iter()
            .filter(|(_, pending)| !pending.items.is_empty())
            .map(|(id, pending)| (id.as_str(), pending.items.len()))
    }

    /// Parks the open session's queue under `current` and opens the one parked for `next`.
    /// A chat without a session id keeps no queue, as it keeps no draft.
    pub(crate) fn park(&mut self, current: Option<&str>, next: Option<&str>) {
        let live = std::mem::take(&mut self.live);
        self.expedite = false;
        if let Some(id) = current {
            if live.items.is_empty() && live.last_sent.is_none() {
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

/// What the user was writing in a chat: the draft (with any queued messages folded in) and
/// its chips.
pub(crate) struct Composer {
    draft: String,
    attachments: Attachments,
}

impl super::AcpSession {
    /// Takes the draft, the chips and the waiting messages, leaving the session empty of them.
    pub(crate) fn take_composer(&mut self) -> Composer {
        let mut draft = std::mem::take(&mut self.draft);
        let mut attachments = self.queue.restore_into(&mut draft);
        attachments.extend(self.context.take_all());
        Composer { draft, attachments }
    }

    /// Puts what the user was writing into this session's composer, before its own draft.
    pub(crate) fn adopt_composer(&mut self, composer: Composer) {
        if !composer.draft.is_empty() {
            prepend(&mut self.draft, &composer.draft);
        }
        let _ = self.context.restore(composer.attachments);
    }

    /// The queue of slot `slot`, without borrowing the rest of the slot.
    pub(in crate::agent) fn queue_of(&self, slot: usize) -> Option<&PromptQueue> {
        if slot == 0 {
            Some(&self.queue)
        } else {
            self.worktree_slots.get(slot - 1).map(|s| &s.queue)
        }
    }
}

#[path = "queue/slot.rs"]
mod slot;

#[cfg(test)]
#[path = "queue/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue/compaction_tests.rs"]
mod compaction_tests;
#[cfg(test)]
#[path = "queue/flow_tests.rs"]
mod flow_tests;
#[cfg(test)]
#[path = "queue/steer_tests.rs"]
mod steer_tests;
#[cfg(test)]
#[path = "queue/swarm_tests.rs"]
mod swarm_tests;
