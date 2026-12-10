//! Submit the current draft to its ACP session, or queue it until the session is ready.
use crate::agent::acp::queue::{MAX_QUEUED, Queued};
use crate::agent::acp::{AcpPhase, ChatEntry, NoteKind};
use crate::app::App;

/// Why a prompt did not reach the agent.
enum Unsent {
    /// The slot is not idle in a session: the prompt waits in the queue.
    NotReady,
    Failed(anyhow::Error),
}

impl App {
    /// Sends a user prompt over the active `ACP` slot: now when it is idle with nothing queued
    /// before it, otherwise in order once the slot is ready (starting the agent if needed).
    pub(crate) fn send_acp_prompt(&mut self, text: &str) {
        self.sync_agent_profile();
        self.drain_worktree_acp_events();
        let trimmed = text.trim();
        if trimmed.is_empty() || self.restricted {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        // The draft's chips go with the message, now or when the queue sends it.
        let attachments = s.context.as_mut().map(|c| c.take_all()).unwrap_or_default();
        let message = Queued {
            text: trimmed.to_owned(),
            attachments,
        };
        self.submit_message(slot, message);
    }

    /// **Retry** on an error: sends the last message the agent received again, with its
    /// attachments, the way a new message goes (now, or queued).
    pub(crate) fn retry_last_prompt(&mut self, slot: usize) {
        if self.restricted {
            return;
        }
        let Some(message) = self
            .agent
            .acp
            .slot_mut(slot)
            .and_then(|s| s.queue.take_last_sent())
        else {
            return self.notify("There is no message to send again", false);
        };
        self.submit_message(slot, message);
    }

    /// Sends `message` now when slot `slot` is idle with nothing queued before it, otherwise
    /// queues it and starts what the slot needs to take it.
    fn submit_message(&mut self, slot: usize, message: Queued) {
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if s.is_ready() && (s.queue.is_empty() || s.queue.is_held()) {
            return self.deliver(slot, message, true);
        }
        if let Err(message) = s.queue.push(message) {
            s.give_back(message);
            return self.notify(
                format!("{MAX_QUEUED} messages are waiting. Send or remove one first."),
                true,
            );
        }
        // A phase other than idle already has an agent or a session on its way.
        if *s.phase == AcpPhase::Idle {
            if s.client.is_none() {
                self.start_slot_agent(slot);
            } else if s.session_id.is_none()
                && let Some(client) = s.client.as_ref()
            {
                // A session that failed to open: open one for the waiting message.
                match client.new_session() {
                    Ok(()) => *s.phase = AcpPhase::Starting,
                    Err(error) => self.fail(error),
                }
            }
        }
        self.pump_queue(slot);
    }

    /// Hands `text` to slot `slot`'s running turn (`_tinyeditor/steer`), when the agent takes
    /// steer messages. Returns whether it went; the agent's answer arrives as
    /// [`tiny_core::agent::acp::AcpEvent::Steered`].
    pub(in crate::agent) fn steer_slot(&mut self, slot: usize, text: &str) -> bool {
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return false;
        };
        if self.restricted || *s.phase != AcpPhase::Busy || !s.capabilities.can_steer {
            return false;
        }
        let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.as_deref()) else {
            return false;
        };
        match client.steer(sid, text) {
            Ok(()) => true,
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    /// Alt/Option+Enter: the draft joins the running turn when the agent takes steer messages
    /// and it carries no attachments (a steer is text); otherwise it is queued as usual.
    pub(in crate::agent) fn steer_draft(&mut self, slot: usize) {
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let text = std::mem::take(s.draft);
        let chips = s.context.as_ref().is_some_and(|c| !c.is_empty());
        if chips || !self.steer_slot(slot, text.trim()) {
            self.send_acp_prompt(&text);
        }
    }

    /// Sends what waits in slot `slot` when it is ready and its queue is not held.
    pub(in crate::agent) fn pump_queue(&mut self, slot: usize) {
        if self.restricted {
            return;
        }
        let batch = self
            .agent
            .acp
            .slot_mut(slot)
            .filter(crate::agent::acp::SlotMut::is_ready)
            .and_then(|s| s.queue.next_batch());
        if let Some(batch) = batch {
            self.deliver(slot, batch, false);
        }
    }

    /// Hands `text` to the agent. A prompt that is not ready waits first in line; a failed one
    /// returns to the draft it came from, or holds the queue it came from.
    fn deliver(&mut self, slot: usize, message: Queued, from_draft: bool) {
        let error = match self.dispatch_prompt(slot, &message) {
            Ok(()) => {
                if let Some(s) = self.agent.acp.slot_mut(slot) {
                    s.queue.sent(message);
                }
                return;
            }
            Err(Unsent::NotReady) => None,
            Err(Unsent::Failed(error)) => Some(error),
        };
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            match (&error, from_draft) {
                (Some(_), true) => s.give_back(message),
                (Some(_), false) => {
                    s.queue.requeue_front(message);
                    s.queue.hold();
                }
                (None, _) => s.queue.requeue_front(message),
            }
        }
        if let Some(error) = error {
            self.fail(error);
        }
    }

    /// Starts the slot's agent so the queue can go once its session opens. When it cannot
    /// start, the messages return to the draft.
    fn start_slot_agent(&mut self, slot: usize) {
        let start = if slot == 0 {
            self.agent_launch()
                .map(|launch| self.ensure_acp_started(launch))
        } else {
            self.reconnect_worktree_chat(slot)
        };
        if let Err(err) = start {
            self.fail(err);
        }
        if let Some(mut s) = self.agent.acp.slot_mut(slot)
            && s.client.is_none()
        {
            s.restore_queue();
        }
    }

    fn dispatch_prompt(&mut self, slot: usize, message: &Queued) -> Result<(), Unsent> {
        let (trimmed, attachments) = (message.text.as_str(), message.attachments.as_slice());
        let referenced = self.with_file_references(slot, trimmed);
        let text = referenced.as_deref().unwrap_or(trimmed);
        let (prompt, media_blocks) = if slot == 0 {
            match (
                self.contextual_prompt(text, attachments),
                self.contextual_media_blocks(text, attachments),
            ) {
                (Ok(p), Ok(m)) => (p, m),
                (Err(error), _) | (_, Err(error)) => return Err(Unsent::Failed(error)),
            }
        } else {
            (None, None)
        };
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return Ok(());
        };
        if !s.is_ready() {
            return Err(Unsent::NotReady);
        }
        let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.clone()) else {
            return Err(Unsent::NotReady);
        };
        if s.capabilities.can_compact_session && trimmed == "/fork" {
            client.fork_session(&sid).map_err(Unsent::Failed)?;
            *s.phase = AcpPhase::Configuring;
            return Ok(());
        }
        if s.capabilities.can_compact_session
            && trimmed.split_whitespace().next() == Some("/compact")
        {
            let summary = trimmed.trim_start_matches("/compact").trim();
            if summary.is_empty() {
                s.push_entry(ChatEntry::note(NoteKind::Info, "Add a summary after /compact with decisions, open work and constraints to retain."));
            } else {
                client.compact(&sid, summary).map_err(Unsent::Failed)?;
                s.compact_between_turns();
            }
            return Ok(());
        }
        if let Some((blocks, _)) = &media_blocks {
            client.prompt_blocks(&sid, blocks)
        } else {
            client.prompt(&sid, prompt.as_deref().unwrap_or(text))
        }
        .map_err(Unsent::Failed)?;
        for preview in media_blocks
            .map(|(_, previews)| previews)
            .unwrap_or_default()
        {
            s.append_image(Some(preview.into()));
        }
        s.start_user(prompt.as_deref().unwrap_or(text));
        s.turn.turn_started();
        *s.phase = AcpPhase::Busy;
        Ok(())
    }
}
