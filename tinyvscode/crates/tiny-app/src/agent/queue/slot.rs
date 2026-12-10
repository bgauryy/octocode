//! The queue's side of a chat slot: compaction locks, readiness, and giving messages back.
use super::{Attachments, Queued, prepend};

impl crate::agent::acp::SlotMut<'_> {
    /// The agent starts (`active`) or ends compacting. The chat locks meanwhile: messages
    /// wait. A compaction inside a turn returns to that turn; one between turns returns to
    /// idle, and the queue then drains.
    pub(in crate::agent) fn compaction(&mut self, active: bool) {
        use crate::agent::acp::AcpPhase::{Busy, Compacting, Idle};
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
        *self.phase = crate::agent::acp::AcpPhase::Compacting;
    }

    /// Connected, in a session and between turns: a prompt can go now.
    pub(in crate::agent) fn is_ready(&self) -> bool {
        *self.phase == crate::agent::acp::AcpPhase::Idle
            && self.client.is_some()
            && self.session_id.is_some()
    }

    /// Returns the waiting messages to the draft, and their attachments to its chips, when
    /// their chat cannot take them.
    pub(in crate::agent) fn restore_queue(&mut self) {
        let attachments = self.queue.restore_into(self.draft);
        self.give_back_attachments(attachments);
    }

    /// Puts one message back in the draft, before what was typed since, with its chips.
    pub(in crate::agent) fn give_back(&mut self, message: Queued) {
        prepend(self.draft, &message.text);
        self.give_back_attachments(message.attachments);
    }

    /// Puts attachments back on the draft's chips; a note names any that do not fit.
    pub(in crate::agent) fn give_back_attachments(&mut self, attachments: Attachments) {
        let Some(context) = self.context.as_mut() else {
            return;
        };
        for notice in context.restore(attachments) {
            self.push_entry(crate::agent::acp::ChatEntry::note(
                crate::agent::acp::NoteKind::Error,
                notice,
            ));
        }
    }
}
