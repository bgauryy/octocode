//! Submit the current draft to its ACP session.
use crate::agent::acp::{AcpPhase, ChatEntry};
use crate::app::App;

impl App {
    /// Sends a user prompt over the active `ACP` slot (starting the root agent if needed).
    pub(crate) fn send_acp_prompt(&mut self, text: &str) {
        self.sync_agent_profile();
        self.drain_worktree_acp_events();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        self.send_slot_prompt(slot, trimmed);
    }

    pub(in crate::agent) fn send_slot_prompt(&mut self, slot: usize, trimmed: &str) {
        if self.restricted {
            return;
        }
        if self
            .agent
            .acp
            .slot_mut(slot)
            .is_some_and(|s| s.client.is_none())
        {
            let start = if slot == 0 {
                self.agent_launch()
                    .map(|launch| self.ensure_acp_started(launch))
            } else {
                self.reconnect_worktree_chat(slot)
            };
            if let Err(err) = start {
                self.fail(err);
            }
            if let Some(s) = self.agent.acp.slot_mut(slot) {
                if s.client.is_some() {
                    *s.submitted = Some(trimmed.to_owned());
                } else {
                    trimmed.clone_into(s.draft);
                }
            }
            return;
        }
        let (prompt, media_blocks) = if slot == 0 {
            match (
                self.contextual_prompt(trimmed),
                self.contextual_media_blocks(trimmed),
            ) {
                (Ok(p), Ok(m)) => (p, m),
                (Err(error), _) | (_, Err(error)) => {
                    trimmed.clone_into(&mut self.agent.acp.draft);
                    return self.fail(error);
                }
            }
        } else {
            (None, None)
        };
        let res = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            let Some(sid) = s.session_id.clone() else {
                if s.client.is_some() && *s.phase != AcpPhase::Idle {
                    *s.submitted = Some(trimmed.to_owned());
                }
                return;
            };
            if *s.phase != AcpPhase::Idle {
                return;
            }
            let Some(client) = s.client.as_ref() else {
                return;
            };
            if s.capabilities.can_compact_session && trimmed == "/fork" {
                match client.fork_session(&sid) {
                    Ok(()) => *s.phase = AcpPhase::Configuring,
                    Err(err) => self.fail(err),
                }
                return;
            }
            if s.capabilities.can_compact_session
                && trimmed.split_whitespace().next() == Some("/compact")
            {
                let summary = trimmed.trim_start_matches("/compact").trim();
                if summary.is_empty() {
                    s.push_entry(ChatEntry::Note("Add a summary after /compact with decisions, open work and constraints to retain.".to_owned()));
                } else {
                    match client.compact(&sid, summary) {
                        Ok(()) => *s.phase = AcpPhase::Compacting,
                        Err(err) => self.fail(err),
                    }
                }
                return;
            }
            let out = if let Some((blocks, _)) = &media_blocks {
                client.prompt_blocks(&sid, blocks)
            } else {
                client.prompt(&sid, prompt.as_deref().unwrap_or(trimmed))
            };
            if out.is_ok() {
                if let Some(context) = s.context.as_mut() {
                    context.current = None;
                }
                if let Some((_, Some(img_bytes))) = media_blocks {
                    s.append_image(Some(img_bytes.into()));
                }
                s.start_user(prompt.as_deref().unwrap_or(trimmed));
                *s.phase = AcpPhase::Busy;
            } else {
                trimmed.clone_into(s.draft);
            }
            out
        };
        if let Err(err) = res {
            self.fail(err);
        }
    }
}
