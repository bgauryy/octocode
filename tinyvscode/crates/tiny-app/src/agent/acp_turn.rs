//! What a chat knows about its turns beyond the transcript, for the controls beside it: the
//! context window the agent last reported (the meter next to Send), the running turn's live
//! totals (`_tinyeditor/turn_usage`) and a provider retry the agent is waiting out.
use std::time::{Duration, Instant};

use tiny_core::agent::acp::{AcpEvent, LiveUsage};
use tiny_core::agent::usage::TurnUsage;

/// The context gauge the agent last reported: the last request's prompt, the window when the
/// agent states it, and the turn's tokens behind them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ContextMeter {
    pub used: u64,
    pub size: Option<u64>,
    pub turn: super::super::context_meter::Breakdown,
}

impl ContextMeter {
    pub(crate) fn tooltip(self) -> String {
        super::super::context_meter::tooltip(self.used, self.size, &self.turn)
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

    /// Takes what a usage report says about the context window and the turn's tokens.
    pub(crate) fn report(&mut self, usage: &TurnUsage) {
        if let Some((used, size)) = usage.gauge() {
            self.context = Some(ContextMeter {
                used,
                size,
                turn: super::super::context_meter::Breakdown {
                    input: usage.exact(usage.input),
                    cached: usage.exact(usage.cache_read),
                    cache_write: usage.exact(usage.cache_write),
                    output: usage.exact(usage.output),
                },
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
        if let Some(used) = usage.context_used {
            self.context = Some(ContextMeter {
                used,
                size: usage.context_size,
                turn: super::super::context_meter::Breakdown {
                    input: usage.input_tokens,
                    cached: usage.cache_read_tokens,
                    cache_write: usage.cache_write_tokens,
                    output: usage.output_tokens,
                },
            });
        }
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
        let meter = turn.context().unwrap();
        assert_eq!((meter.used, meter.size), (50_000, Some(200_000)));
        assert_eq!(
            crate::agent::context_meter::label(meter.used, meter.size),
            "50k / 200k"
        );
        assert!(
            (crate::agent::context_meter::share(meter.used, meter.size).unwrap() - 0.25).abs()
                < f32::EPSILON
        );
        // The Tiny Agent with no catalog window: the last prompt alone, no fill to claim room.
        let no_window = tiny_core::agent::usage::TurnUsage {
            last_prompt: Some(48_213),
            ..Default::default()
        };
        turn.report(&no_window);
        let meter = turn.context().unwrap();
        assert_eq!(
            (
                crate::agent::context_meter::label(meter.used, meter.size),
                crate::agent::context_meter::share(meter.used, meter.size)
            ),
            ("48.2k used".to_owned(), None)
        );
        let zero = ContextMeter {
            used: 9,
            size: Some(0),
            ..ContextMeter::default()
        };
        assert_eq!(
            crate::agent::context_meter::share(zero.used, zero.size),
            None
        );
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

    /// A live frame moves the gauge each round: the last request, never the turn's sum.
    #[test]
    fn a_live_frame_with_a_gauge_moves_the_meter_with_the_turns_cache_figures() {
        let mut turn = TurnState::default();
        turn.live_report(tiny_core::agent::acp::LiveUsage {
            input_tokens: Some(120_000),
            cache_read_tokens: Some(96_000),
            cache_write_tokens: Some(4_000),
            output_tokens: Some(900),
            context_used: Some(48_213),
            context_size: Some(1_000_000),
            ..Default::default()
        });
        let meter = turn.context().unwrap();
        assert_eq!(
            crate::agent::context_meter::label(meter.used, meter.size),
            "48.2k / 1M"
        );
        assert_eq!(meter.turn.hit_rate(), Some(80));
        assert!(meter.tooltip().contains(
            "This turn · 120k in · 96k cached · 4k cache write · 20k uncached · 900 out · 80% hit"
        ));
        turn.live_report(tiny_core::agent::acp::LiveUsage::default());
        assert_eq!(
            turn.context().map(|m| m.used),
            Some(48_213),
            "a frame without a gauge keeps it"
        );
    }
}
