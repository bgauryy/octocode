//! One public activity label for the visible turn, shared by dock and editor chats.

use egui::{Color32, Label, RichText, Ui, WidgetInfo};
use tiny_core::agent::event::Outcome;

use super::{AcpPhase, ChatEntry, acp::chat_text::Role};
use tiny_ui::design::{self, loader};

/// The side of the arc beside a status: the height of its text's capitals and a little more.
const ARC: f32 = 13.0;

#[derive(Debug, PartialEq, Eq)]
enum Indicator {
    Still,
    WaitArc,
    TextSweep,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Activity<'a> {
    text: &'a str,
    indicator: Indicator,
}

pub(super) fn current(
    phase: AcpPhase,
    awaiting_prompt: Option<tiny_core::agent::acp::PromptKind>,
    entries: &[ChatEntry],
    visible_thought: bool,
) -> Option<Activity<'_>> {
    let transition = match phase {
        AcpPhase::Starting => "Connecting to agent…",
        AcpPhase::LoadingSaved => "Opening conversation…",
        AcpPhase::Configuring => "Updating session…",
        AcpPhase::Compacting => "Compacting conversation…",
        AcpPhase::Cancelling => "Stopping response…",
        AcpPhase::Busy => "",
        // Authentication controls already provide the status and next action.
        AcpPhase::NeedsAuthentication | AcpPhase::Authenticating | AcpPhase::Idle => return None,
    };
    if !transition.is_empty() {
        return Some(Activity {
            text: transition,
            indicator: Indicator::WaitArc,
        });
    }
    if let Some(kind) = awaiting_prompt {
        let text = match kind {
            tiny_core::agent::acp::PromptKind::Question => "Waiting for your answer",
            tiny_core::agent::acp::PromptKind::Permission => "Waiting for approval",
        };
        return Some(Activity {
            text,
            indicator: Indicator::Still,
        });
    }
    if visible_thought && entries.last().and_then(ChatEntry::role) == Some(Role::Thought) {
        // Its interactive transcript header owns this status and its repaint.
        return None;
    }
    if entries.last().and_then(ChatEntry::role) == Some(Role::Thought) {
        return Some(Activity {
            text: "Thinking…",
            indicator: Indicator::WaitArc,
        });
    }
    let running = entries
        .iter()
        .rev()
        .take_while(|row| row.role() != Some(Role::User))
        .find_map(|row| match row {
            ChatEntry::Tool(tool) if tool.outcome == Outcome::Running && !tool.title.is_empty() => {
                Some(tool.title.as_str())
            }
            _ => None,
        });
    let (text, indicator) = match running {
        Some(tool) => (tool, Indicator::TextSweep),
        None if entries.last().and_then(ChatEntry::role) == Some(Role::Agent) => {
            ("Responding…", Indicator::TextSweep)
        }
        None => ("Thinking…", Indicator::WaitArc),
    };
    Some(Activity { text, indicator })
}

impl Activity<'_> {
    pub(super) fn show(&self, ui: &mut Ui, base: Color32, highlight: Color32) {
        if self.indicator == Indicator::WaitArc {
            ui.horizontal(|ui| {
                loader::wait_arc(ui, ARC, base);
                self.label(ui, base, highlight);
            });
        } else {
            self.label(ui, base, highlight);
        }
    }

    fn label(&self, ui: &mut Ui, base: Color32, highlight: Color32) {
        let label = Label::new(
            RichText::new(self.text)
                .size(design::STATUS_TEXT)
                .color(base),
        )
        .selectable(false)
        .truncate();
        let (pos, galley, response) = label.layout_in_ui(ui);
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), self.text));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
        loader::text_sweep(
            ui,
            pos,
            &galley,
            response.rect,
            (base, highlight),
            self.indicator == Indicator::TextSweep,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_core::agent::acp::ToolUpdate;

    fn tool(outcome: Outcome) -> ChatEntry {
        ChatEntry::Tool(ToolUpdate {
            id: "call".into(),
            title: "Search workspace symbols".into(),
            outcome,
            locations: vec![],
            has_diff: false,
            request: None,
            output: None,
        })
    }

    #[test]
    fn chat_accessibility_announces_waiting_for_approval() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.enable_accesskit();
        let activity = current(
            AcpPhase::Busy,
            Some(tiny_core::agent::acp::PromptKind::Permission),
            &[],
            false,
        )
        .unwrap();
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            activity.show(ui, Color32::GRAY, Color32::WHITE);
        });
        frame.textures_delta.clear();
        let tree = frame.platform_output.accesskit_update.unwrap();
        let (_, status) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(activity.text) || n.value() == Some(activity.text))
            .unwrap();
        assert_eq!(status.live(), Some(egui::accesskit::Live::Polite));
    }

    #[test]
    fn activity_tracks_just_the_current_turn_and_pauses_for_consent() {
        let running = tool(Outcome::Running);
        let old_turn = [running, ChatEntry::User("Again".into())];
        assert_eq!(
            current(AcpPhase::Busy, None, &old_turn, false)
                .unwrap()
                .text,
            "Thinking…"
        );
        let active = [tool(Outcome::Running)];
        let activity = current(AcpPhase::Busy, None, &active, false).unwrap();
        assert_eq!(activity.indicator, Indicator::TextSweep);
        assert_eq!(activity.text, "Search workspace symbols");
        assert_eq!(
            current(
                AcpPhase::Busy,
                Some(tiny_core::agent::acp::PromptKind::Permission),
                &active,
                false
            ),
            Some(Activity {
                text: "Waiting for approval",
                indicator: Indicator::Still,
            })
        );
        assert_eq!(
            current(
                AcpPhase::Busy,
                Some(tiny_core::agent::acp::PromptKind::Question),
                &active,
                false
            ),
            Some(Activity {
                text: "Waiting for your answer",
                indicator: Indicator::Still,
            })
        );
        for phase in [
            AcpPhase::Idle,
            AcpPhase::NeedsAuthentication,
            AcpPhase::Authenticating,
        ] {
            assert!(current(phase, None, &active, false).is_none());
        }
        for (phase, label, indicator) in [
            (
                AcpPhase::Starting,
                "Connecting to agent…",
                Indicator::WaitArc,
            ),
            (
                AcpPhase::LoadingSaved,
                "Opening conversation…",
                Indicator::WaitArc,
            ),
            (
                AcpPhase::Configuring,
                "Updating session…",
                Indicator::WaitArc,
            ),
            (
                AcpPhase::Compacting,
                "Compacting conversation…",
                Indicator::WaitArc,
            ),
            (
                AcpPhase::Cancelling,
                "Stopping response…",
                Indicator::WaitArc,
            ),
        ] {
            assert_eq!(
                current(phase, None, &active, false),
                Some(Activity {
                    text: label,
                    indicator
                })
            );
        }
        let complete = [
            tool(Outcome::Ok(String::new())),
            ChatEntry::Continuation {
                state: crate::agent::acp::chat_text::ReplyState::Streaming,
                role: Role::Agent,
                text: "Ready".into(),
            },
        ];
        assert_eq!(
            current(AcpPhase::Busy, None, &complete, false)
                .unwrap()
                .text,
            "Responding…"
        );
    }
}
