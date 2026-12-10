//! One public activity label for the visible turn, shared by dock and editor chats.

use egui::{Color32, Label, RichText, Ui, WidgetInfo};
use tiny_core::agent::event::Outcome;

use super::{AcpPhase, ChatEntry, acp::chat_text::Role};
use tiny_ui::design::{self, loader};

/// The side of the arc beside a status: the height of its text's capitals and a little more.
const ARC: f32 = 13.0;
const STOPPING_RESPONSE: &str = "Stopping response…";

#[derive(Debug, PartialEq, Eq)]
enum Indicator {
    Still,
    WaitArc,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Activity<'a> {
    text: std::borrow::Cow<'a, str>,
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
        AcpPhase::Cancelling => STOPPING_RESPONSE,
        AcpPhase::Busy => "",
        // Authentication controls already provide the status and next action.
        AcpPhase::NeedsAuthentication | AcpPhase::Authenticating | AcpPhase::Idle => return None,
    };
    if !transition.is_empty() {
        return Some(Activity {
            text: transition.into(),
            indicator: Indicator::WaitArc,
        });
    }
    if let Some(kind) = awaiting_prompt {
        let text = match kind {
            tiny_core::agent::acp::PromptKind::Question => "Waiting for your answer",
            tiny_core::agent::acp::PromptKind::Permission => "Waiting for approval",
        };
        return Some(Activity {
            text: text.into(),
            indicator: Indicator::Still,
        });
    }
    if visible_thought && entries.last().and_then(ChatEntry::role) == Some(Role::Thought) {
        // Its interactive transcript header owns this status and its repaint.
        return None;
    }
    if entries.last().and_then(ChatEntry::role) == Some(Role::Thought) {
        return Some(Activity {
            text: "Thinking…".into(),
            indicator: Indicator::WaitArc,
        });
    }
    // A running tool shows its own row in the transcript; the status says only the phase.
    let running = entries
        .iter()
        .rev()
        .take_while(|row| row.role() != Some(Role::User))
        .any(|row| matches!(row, ChatEntry::Tool(tool) if tool.outcome == Outcome::Running));
    let (text, indicator) = if running {
        (WORKING, Indicator::Still)
    } else if entries.last().and_then(ChatEntry::role) == Some(Role::Agent) {
        ("Responding…", Indicator::Still)
    } else {
        ("Thinking…", Indicator::WaitArc)
    };
    Some(Activity {
        text: text.into(),
        indicator,
    })
}

const WORKING: &str = "Working";

/// `42s`, `3m 05s`, `1h 02m`.
fn elapsed_label(elapsed: std::time::Duration) -> String {
    let secs = elapsed.as_secs();
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs / 60 % 60),
    }
}

impl Activity<'_> {
    /// The working phase with how long the turn has run: `Working · 42s`.
    pub(super) fn with_elapsed(mut self, elapsed: Option<std::time::Duration>) -> Self {
        if self.text == WORKING
            && let Some(elapsed) = elapsed
        {
            self.text = format!("{WORKING} · {}", elapsed_label(elapsed)).into();
        }
        self
    }

    /// Whether the status counts time and wants a frame each second.
    pub(super) fn ticks(&self) -> bool {
        self.text.starts_with(WORKING)
    }

    fn caption(&self) -> &str {
        if self.text == STOPPING_RESPONSE {
            "Stopping…"
        } else {
            self.text.as_ref()
        }
    }

    pub(super) fn width(&self, ui: &Ui) -> f32 {
        let icon = if self.indicator == Indicator::WaitArc {
            ARC + ui.spacing().item_spacing.x
        } else {
            0.0
        };
        icon + design::label_galley(
            ui,
            self.caption(),
            design::STATUS_TEXT,
            ui.visuals().weak_text_color(),
            f32::INFINITY,
        )
        .size()
        .x
    }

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

    fn label(&self, ui: &mut Ui, base: Color32, _highlight: Color32) {
        let caption = self.caption();
        let label = Label::new(RichText::new(caption).size(design::STATUS_TEXT).color(base))
            .selectable(false)
            .truncate();
        let (pos, galley, response) = label.layout_in_ui(ui);
        response.widget_info(|| {
            WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), self.text.as_ref())
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
        // Centered on the row it sits in, like the meter and Send, and clipped only at the
        // row's edges so a descender is never cut.
        let row = ui.max_rect();
        let pos = egui::pos2(pos.x, row.center().y - galley.size().y / 2.0);
        let clip = egui::Rect::from_x_y_ranges(response.rect.x_range(), row.y_range());
        ui.painter()
            .with_clip_rect(clip.intersect(ui.clip_rect()))
            .galley(pos, galley, base);
        if caption != self.text {
            response.on_hover_text(self.text.as_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_core::agent::acp::ToolUpdate;

    fn tool(outcome: Outcome) -> ChatEntry {
        ChatEntry::Tool(ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            id: "call".into(),
            title: "Search workspace symbols".into(),
            outcome,
            locations: vec![],
            has_diff: false,
            request: None,
            output: None,
            diffs: Vec::new(),
            workers: None,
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
            .find(|(_, n)| {
                n.label() == Some(activity.text.as_ref())
                    || n.value() == Some(activity.text.as_ref())
            })
            .unwrap();
        assert_eq!(status.live(), Some(egui::accesskit::Live::Polite));
    }

    #[test]
    fn stopping_uses_a_short_caption_and_announces_the_complete_status() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.enable_accesskit();
        let activity = current(AcpPhase::Cancelling, None, &[], false).unwrap();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            activity.show(ui, Color32::GRAY, Color32::WHITE);
        });
        assert!(output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == "Stopping…")
        }));
        assert!(
            output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(STOPPING_RESPONSE)
                    || node.value() == Some(STOPPING_RESPONSE),)
        );
        output.drop_without_applying_deltas();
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
        assert_eq!(activity.indicator, Indicator::Still);
        assert_eq!(activity.text, "Working", "the tool's own row names it");
        let timed = activity.with_elapsed(Some(std::time::Duration::from_secs(185)));
        assert_eq!(timed.text, "Working · 3m 05s");
        assert!(timed.ticks());
        assert_eq!(
            current(
                AcpPhase::Busy,
                Some(tiny_core::agent::acp::PromptKind::Permission),
                &active,
                false
            ),
            Some(Activity {
                text: "Waiting for approval".into(),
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
                text: "Waiting for your answer".into(),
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
                    text: label.into(),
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
