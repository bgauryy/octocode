//! Submit the current draft to its ACP session, or queue it until the session is ready.
use crate::agent::acp::queue::{self, MAX_QUEUED};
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
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if s.is_ready() && (s.queue.is_empty() || s.queue.is_held()) {
            return self.deliver(slot, trimmed.to_owned(), true);
        }
        if s.queue.push(trimmed).is_err() {
            queue::prepend(s.draft, trimmed);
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
    fn deliver(&mut self, slot: usize, text: String, from_draft: bool) {
        let error = match self.dispatch_prompt(slot, &text) {
            Ok(()) => return,
            Err(Unsent::NotReady) => None,
            Err(Unsent::Failed(error)) => Some(error),
        };
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            match (&error, from_draft) {
                (Some(_), true) => queue::prepend(s.draft, &text),
                (Some(_), false) => {
                    s.queue.requeue_front(text);
                    s.queue.hold();
                }
                (None, _) => s.queue.requeue_front(text),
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

    fn dispatch_prompt(&mut self, slot: usize, trimmed: &str) -> Result<(), Unsent> {
        let referenced = self.with_file_references(slot, trimmed);
        let text = referenced.as_deref().unwrap_or(trimmed);
        let (prompt, media_blocks) = if slot == 0 {
            match (
                self.contextual_prompt(text),
                self.contextual_media_blocks(text),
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
        if let Some(context) = s.context.as_mut() {
            context.current = None;
        }
        if let Some((_, Some(img_bytes))) = media_blocks {
            s.append_image(Some(img_bytes.into()));
        }
        s.start_user(prompt.as_deref().unwrap_or(text));
        *s.phase = AcpPhase::Busy;
        Ok(())
    }
}
