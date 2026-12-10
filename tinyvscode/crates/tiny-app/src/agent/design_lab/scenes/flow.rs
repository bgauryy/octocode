//! Advance the same turn a step at a time. Each step mutates the existing transcript.

use tiny_core::agent::{acp::PromptKind, event::ActivityLog};

use super::{AcpPhase, PROMPT, REPLY, Scene, Specimen, THOUGHT, test_tool};
use crate::agent::{AcpSession, acp::queue::Queued, transcript::PromptReply};

#[derive(Clone, Copy)]
pub(super) enum Step {
    Thinking,
    Tool,
    Streaming,
}

impl Step {
    pub(super) fn from_scene(scene: Scene) -> Option<Self> {
        match scene {
            Scene::Thinking => Some(Self::Thinking),
            Scene::RunningTool | Scene::Queued | Scene::Terminal => Some(Self::Tool),
            Scene::Streaming => Some(Self::Streaming),
            _ => None,
        }
    }
}

impl Specimen {
    pub(in crate::agent::design_lab) fn open_history(&mut self, index: usize, title: &str) {
        self.selected_session = index;
        self.chat = AcpSession::default();
        self.flow = None;
        self.side = super::super::preview::Side::None;
        if let Some(mut slot) = self.chat.slot_mut(0) {
            slot.start_user(title);
            slot.append_markdown(
                "This saved conversation is available in the preview.",
                false,
            );
            slot.finish_turn("end_turn", None);
        }
    }

    pub(in crate::agent::design_lab) fn run_sample(&mut self) {
        PROMPT.clone_into(&mut self.chat.draft);
        self.send();
    }

    pub(in crate::agent::design_lab) fn send(&mut self) {
        if self.chat.draft.trim().is_empty() {
            return;
        }
        let draft = std::mem::take(&mut self.chat.draft);
        if self.chat.phase == AcpPhase::Busy {
            if let Err(queued) = self.chat.queue.push(Queued::text(draft)) {
                self.chat.draft = queued.text;
            }
        } else {
            self.begin(&draft);
        }
    }

    fn begin(&mut self, prompt: &str) {
        if let Some(mut slot) = self.chat.slot_mut(0) {
            slot.start_user(prompt);
            slot.append_markdown(THOUGHT, true);
            *slot.phase = AcpPhase::Busy;
            self.flow = Some(Step::Thinking);
        }
    }

    pub(in crate::agent::design_lab) fn next_step(&self) -> Option<&'static str> {
        match self.flow? {
            Step::Thinking => Some("Start tool"),
            Step::Tool => Some("Stream reply"),
            Step::Streaming => Some("Finish reply"),
        }
    }

    pub(in crate::agent::design_lab) fn advance(&mut self) {
        let Some(step) = self.flow else { return };
        let Some(mut slot) = self.chat.slot_mut(0) else {
            return;
        };
        self.flow = match step {
            Step::Thinking => {
                slot.merge_tool(test_tool(Scene::RunningTool), 0, 0);
                Some(Step::Tool)
            }
            Step::Tool => {
                slot.merge_tool(test_tool(Scene::CompleteTool), 0, 0);
                slot.append_markdown("The `--json` option is wired into the parser. ", false);
                Some(Step::Streaming)
            }
            Step::Streaming => {
                slot.append_markdown("\n\n", false);
                slot.append_markdown(REPLY, false);
                slot.finish_turn("end_turn", None);
                None
            }
        };
        if self.flow.is_none() {
            self.drain_queue();
        }
    }

    pub(in crate::agent::design_lab) fn stop(&mut self) {
        self.flow = None;
        self.chat.pending.clear();
        if let Some(mut slot) = self.chat.slot_mut(0) {
            slot.close_tool_cards(0, 0, &mut ActivityLog::default());
            slot.finish_turn("cancelled", None);
        }
    }

    pub(in crate::agent::design_lab) fn send_queued(&mut self) {
        if self.chat.phase == AcpPhase::Busy {
            self.stop();
        }
        self.chat.queue.resume();
        self.drain_queue();
    }

    fn drain_queue(&mut self) {
        if let Some(next) = self.chat.queue.next_batch() {
            self.begin(&next.text);
        }
    }

    pub(in crate::agent::design_lab) fn answer(&mut self, answer: PromptReply) {
        let (id, answer) = match answer {
            PromptReply::Select(id, answer) | PromptReply::Custom(id, answer) => (id, answer),
        };
        let Some(request) = self
            .chat
            .pending
            .first()
            .filter(|request| request.request_id == id)
        else {
            return;
        };
        let kind = request.kind;
        self.chat.pending.clear();
        if let Some(mut slot) = self.chat.slot_mut(0) {
            let message = if kind == PromptKind::Question {
                format!("I’ll document the output in **{answer}**.")
            } else if answer == "deny" {
                slot.merge_tool(test_tool(Scene::Denied), 0, 0);
                "The command was denied. No tests were started.".into()
            } else {
                slot.merge_tool(test_tool(Scene::CompleteTool), 0, 0);
                "Approval received. The sample test run completed with 14 passing tests.".into()
            };
            slot.append_markdown(&message, false);
            slot.finish_turn("end_turn", None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{ChatEntry, acp::chat_text::ReplyState};
    use tiny_core::agent::event::Outcome;

    #[test]
    fn example_turn_advances_one_tool_and_settles_the_reply() {
        let mut model = Specimen::new(Scene::Empty);
        model.run_sample();
        assert_eq!(model.chat.phase, AcpPhase::Busy);
        assert!(matches!(
            model.chat.entries.last(),
            Some(ChatEntry::Thought { .. })
        ));
        model.advance();
        assert!(
            matches!(model.chat.entries.last(), Some(ChatEntry::Tool(tool)) if tool.outcome == Outcome::Running)
        );
        model.advance();
        assert_eq!(
            model
                .chat
                .entries
                .iter()
                .filter(|entry| matches!(entry, ChatEntry::Tool(_)))
                .count(),
            1
        );
        assert_eq!(
            model.chat.entries.last().and_then(ChatEntry::reply_state),
            Some(ReplyState::Streaming)
        );
        model.advance();
        assert_eq!(model.chat.phase, AcpPhase::Idle);
        assert_eq!(
            model.chat.entries.last().and_then(ChatEntry::reply_state),
            Some(ReplyState::Complete)
        );
        assert!(model.next_step().is_none());
    }

    #[test]
    fn stopping_cancels_further_mock_steps_and_holds_the_queue() {
        let mut model = Specimen::new(Scene::Queued);
        model.stop();
        model.advance();
        assert_eq!(model.chat.phase, AcpPhase::Idle);
        assert!(model.chat.queue.is_held());
        assert!(!model.chat.queue.is_empty());
        assert!(model.chat.entries.iter().any(
            |entry| matches!(entry, ChatEntry::Tool(tool) if tool.outcome == Outcome::Unconfirmed)
        ));
    }

    #[test]
    fn approval_is_resolved_only_in_the_preview() {
        let mut model = Specimen::new(Scene::Approval);
        model.answer(PromptReply::Select(1, "deny".into()));
        assert!(model.chat.pending.is_empty());
        assert!(model.chat.client.is_none());
        assert!(model.chat.entries.iter().any(|entry| matches!(entry, ChatEntry::Tool(tool) if matches!(tool.outcome, Outcome::Error(_)))));
    }
}
