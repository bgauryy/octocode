//! What a chat knows about its turns beyond the transcript, for the controls beside it: the
//! context window the agent last reported (the meter next to Send), the running turn's live
//! totals (`_tinyeditor/turn_usage`) and a provider retry the agent is waiting out.
use std::time::{Duration, Instant};

use tiny_core::agent::acp::{AcpEvent, LiveUsage};
use tiny_core::agent::usage::TurnUsage;

/// The context window the agent last reported: tokens in use and the window's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContextMeter {
    pub used: u64,
    pub size: u64,
}

impl ContextMeter {
    /// The share of the window in use, `0.0..=1.0`.
    pub(crate) fn fill(self) -> f32 {
        if self.size == 0 {
            return 0.0;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a share for a meter: f64 holds token counts far past any window"
        )]
        let share = self.used as f64 / self.size as f64;
        #[expect(clippy::cast_possible_truncation, reason = "clamped to 0..=1 first")]
        let share = share.clamp(0.0, 1.0) as f32;
        share
    }
}

/// The agent waits to retry a provider request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Retry {
    pub attempt: u32,
    pub max_attempts: u32,
    /// `rate_limited`, `overloaded`, `server_error` or `network`.
    pub reason: String,
    /// When the agent tries again.
    pub due: Instant,
}

impl Retry {
    /// How long until the next attempt, `0` once it is due.
    #[allow(
        dead_code,
        reason = "read by ui's turn footer, retry banner and header"
    )]
    pub(crate) fn remaining(&self, now: Instant) -> Duration {
        self.due.saturating_duration_since(now)
    }
}

/// Per-chat turn state, kept with the slot and reset with the session.
#[derive(Debug, Default)]
pub(crate) struct TurnState {
    context: Option<ContextMeter>,
    live: Option<LiveUsage>,
    retry: Option<Retry>,
    /// When the running turn began.
    started: Option<Instant>,
}

impl TurnState {
    /// The latest context window, kept until a report replaces it or the session changes.
    pub(crate) fn context(&self) -> Option<ContextMeter> {
        self.context
    }

    /// Takes what a usage report says about the context window.
    pub(crate) fn report(&mut self, usage: &TurnUsage) {
        if let Some(window) = usage.context {
            self.context = Some(ContextMeter {
                used: window.used,
                size: window.size,
            });
        }
    }

    /// The running (or last) turn's live totals: elapsed time, requests, tokens and
    /// subagents. Cleared when the next turn starts.
    #[allow(
        dead_code,
        reason = "read by ui's turn footer, retry banner and header"
    )]
    pub(crate) fn live(&self) -> Option<&LiveUsage> {
        self.live.as_ref()
    }

    pub(crate) fn live_report(&mut self, usage: LiveUsage) {
        self.live = Some(usage);
    }

    /// The retry the agent is waiting out, until its next output or the turn's end.
    #[allow(
        dead_code,
        reason = "read by ui's turn footer, retry banner and header"
    )]
    pub(crate) fn retry(&self) -> Option<&Retry> {
        self.retry.as_ref()
    }

    pub(crate) fn retrying(&mut self, retry: Retry) {
        self.retry = Some(retry);
    }

    /// The agent produced output again: any retry is over.
    pub(crate) fn progressed(&mut self) {
        self.retry = None;
    }

    /// A new turn starts: its totals start from nothing and no retry is pending.
    pub(crate) fn turn_started(&mut self) {
        self.live = None;
        self.retry = None;
        self.started = Some(Instant::now());
    }

    /// How long the running turn has run.
    pub(crate) fn elapsed(&self, now: Instant) -> Option<Duration> {
        self.started
            .map(|started| now.saturating_duration_since(started))
    }

    /// The turn ended: no retry is pending; its totals stay for the footer.
    pub(crate) fn turn_ended(&mut self) {
        self.retry = None;
        self.started = None;
    }

    /// A different session starts with nothing known.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl super::AcpSession {
    /// The turn state of slot `slot` (`0` = root), for the views beside the composer.
    #[allow(
        dead_code,
        reason = "read by ui's turn footer, retry banner and header"
    )]
    pub(crate) fn turn_of(&self, slot: usize) -> Option<&TurnState> {
        if slot == 0 {
            Some(&self.turn)
        } else {
            self.worktree_slots.get(slot - 1).map(|s| &s.turn)
        }
    }
}

impl crate::app::App {
    /// Keeps the turn state in step with the stream: output ends a retry, and so does the
    /// turn's end.
    pub(in crate::agent) fn follow_turn(&mut self, slot: usize, event: &AcpEvent) {
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        match event {
            AcpEvent::AgentChunk { .. }
            | AcpEvent::ThoughtChunk { .. }
            | AcpEvent::ToolCall { .. }
            | AcpEvent::Image { .. } => s.turn.progressed(),
            AcpEvent::TurnFinished { .. } | AcpEvent::Error(_) | AcpEvent::Exited(_) => {
                s.turn.turn_ended();
            }
            _ => {}
        }
    }

    /// Stops one worker of the running `swarm` call `tool_call` (`tinyeditor/swarmStop`); the
    /// other workers keep running. A failure is noted in the chat.
    pub(crate) fn stop_swarm_worker(&mut self, slot: usize, tool_call: &str, worker: &str) {
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let result = match (s.client.as_ref(), s.session_id.as_deref()) {
            (Some(client), Some(sid)) if s.capabilities.can_stop_swarm_worker => {
                client.stop_swarm_worker(sid, tool_call, worker)
            }
            _ => Err(anyhow::anyhow!(
                "This agent cannot stop one worker of a swarm"
            )),
        };
        if let Err(error) = result {
            s.push_entry(super::ChatEntry::note(
                super::NoteKind::Error,
                format!("Could not stop the worker. {error}"),
            ));
        }
    }

    /// The events only the turn state takes: live totals, a retry and a steer's answer.
    pub(in crate::agent) fn on_turn_event(&mut self, slot: usize, event: AcpEvent) {
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        match event {
            AcpEvent::TurnUsage { usage, .. } => s.turn.live_report(usage),
            AcpEvent::Retry {
                attempt,
                max_attempts,
                retry_in_ms,
                reason,
                ..
            } => s.turn.retrying(Retry {
                attempt,
                max_attempts,
                reason,
                due: Instant::now() + Duration::from_millis(retry_in_ms),
            }),
            AcpEvent::Steered { text, result, .. } => match result {
                // The agent echoes a taken steer as a user message when it reaches the model.
                Ok(()) => {}
                Err(error) => {
                    // A refused steer goes first in line, to send when the turn ends.
                    s.queue.requeue_front(super::queue::Queued {
                        text,
                        attachments: Vec::new(),
                    });
                    s.push_entry(super::ChatEntry::note(
                        super::NoteKind::Error,
                        format!("The agent did not take the message mid-turn. {error}"),
                    ));
                }
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ContextMeter, TurnState};

    #[test]
    fn the_meter_keeps_the_latest_window_and_its_share_stays_in_range() {
        let mut turn = TurnState::default();
        assert!(turn.context().is_none());
        let mut usage = tiny_core::agent::usage::TurnUsage::default();
        turn.report(&usage);
        assert!(
            turn.context().is_none(),
            "a report without a window keeps none"
        );
        usage.context = Some(tiny_core::agent::usage::ContextWindow {
            used: 50_000,
            size: 200_000,
        });
        turn.report(&usage);
        assert_eq!(
            turn.context(),
            Some(ContextMeter {
                used: 50_000,
                size: 200_000
            })
        );
        assert!((turn.context().unwrap().fill() - 0.25).abs() < f32::EPSILON);
        assert!((ContextMeter { used: 9, size: 0 }.fill()).abs() < f32::EPSILON);
        assert!((ContextMeter { used: 9, size: 3 }.fill() - 1.0).abs() < f32::EPSILON);
        turn.reset();
        assert!(turn.context().is_none());
    }

    #[test]
    fn live_totals_last_until_the_next_turn_and_a_retry_until_output_or_the_end() {
        use std::time::{Duration, Instant};
        let mut turn = TurnState::default();
        turn.live_report(tiny_core::agent::acp::LiveUsage {
            model_requests: 3,
            ..Default::default()
        });
        let now = Instant::now();
        let retry = super::Retry {
            attempt: 1,
            max_attempts: 3,
            reason: "overloaded".into(),
            due: now + Duration::from_secs(2),
        };
        turn.retrying(retry.clone());
        assert_eq!(turn.retry(), Some(&retry));
        assert_eq!(
            retry.remaining(now + Duration::from_secs(5)),
            Duration::ZERO
        );
        turn.progressed();
        assert!(turn.retry().is_none());
        turn.retrying(retry);
        turn.turn_ended();
        assert!(turn.retry().is_none());
        assert_eq!(
            turn.live().map(|l| l.model_requests),
            Some(3),
            "kept for the footer"
        );
        turn.turn_started();
        assert!(turn.live().is_none());
    }
}
