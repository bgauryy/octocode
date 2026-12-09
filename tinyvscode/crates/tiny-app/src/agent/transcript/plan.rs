//! Keep the current plan compact in the transcript, with a status for every step.
use egui::{
    CollapsingHeader, Color32, Label, Pos2, RichText, Sense, TextFormat, TextStyle, Ui,
    text::LayoutJob, vec2,
};
use tiny_core::agent::acp::{PlanEntry, PlanStatus};

use crate::agent::chat_plan::PlanOutcome;
use tiny_ui::{design, theme::mix};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Completed,
    Running,
    AwaitingOutcome,
    Pending,
    Unfinished,
}

impl Step {
    fn new(status: &PlanStatus, outcome: PlanOutcome, cancelling: bool) -> Self {
        match (status, outcome) {
            (PlanStatus::Completed, _) => Self::Completed,
            (PlanStatus::InProgress, PlanOutcome::Active) if cancelling => Self::AwaitingOutcome,
            (PlanStatus::InProgress, PlanOutcome::Active) => Self::Running,
            (PlanStatus::Pending, PlanOutcome::Active) => Self::Pending,
            _ => Self::Unfinished,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Running => "In progress",
            Self::AwaitingOutcome => "Awaiting outcome",
            Self::Pending => "Pending",
            Self::Unfinished => "Unfinished",
        }
    }

    fn paint(self, ui: &Ui, center: Pos2, tone: Color32) {
        let mark = match self {
            Self::Completed => design::glyphs::StepMark::Done,
            Self::Running | Self::AwaitingOutcome => design::glyphs::StepMark::Active,
            Self::Pending => design::glyphs::StepMark::Pending,
            Self::Unfinished => design::glyphs::StepMark::Skipped,
        };
        design::glyphs::step_mark(ui.painter(), center, mark, tone);
    }
}

pub(super) fn show(
    ui: &mut Ui,
    entries: &[PlanEntry],
    outcome: PlanOutcome,
    cancelling: bool,
    can_animate: bool,
    (ink, muted, added): (Color32, Color32, Color32),
) {
    let completed = entries
        .iter()
        .filter(|entry| entry.status == PlanStatus::Completed)
        .count();
    let status = match outcome {
        PlanOutcome::Active | PlanOutcome::Finished => "",
        PlanOutcome::Stopped => " · Stopped",
        PlanOutcome::Failed => " · Failed",
        PlanOutcome::Interrupted => " · Interrupted",
    };
    // The chevron is a 16-point codicon: egui's own indent is narrower than it.
    ui.spacing_mut().indent = super::GUTTER;
    let mut header = LayoutJob::default();
    header.append(
        "Tasks",
        0.0,
        TextFormat::simple(TextStyle::Body.resolve(ui.style()), ink),
    );
    header.append(
        &format!("  {completed}/{} complete{status}", entries.len()),
        0.0,
        TextFormat::simple(TextStyle::Small.resolve(ui.style()), muted),
    );
    let response = CollapsingHeader::new(header)
        .id_salt("task-plan")
        .show_background(false)
        .icon(|ui, openness, response| {
            let ink = ui.visuals().weak_text_color();
            design::chevron(ui, response.rect.center(), openness > 0.5, ink);
        })
        .default_open(outcome == PlanOutcome::Active || completed < entries.len())
        .show(ui, |ui| {
            rows(
                ui,
                entries,
                outcome,
                cancelling,
                can_animate,
                (ink, muted, added),
            );
        });
    design::focus_ring(ui, &response.header_response);
}

fn rows(
    ui: &mut Ui,
    entries: &[PlanEntry],
    outcome: PlanOutcome,
    cancelling: bool,
    can_animate: bool,
    (ink, muted, added): (Color32, Color32, Color32),
) {
    let animate = can_animate && outcome == PlanOutcome::Active;
    let font = TextStyle::Body.resolve(ui.style());
    let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = design::UNIT;
        for entry in entries {
            ui.horizontal_top(|ui| {
                let step = Step::new(&entry.status, outcome, cancelling);
                let (rect, mark) = ui.allocate_exact_size(vec2(13.0, line_height), Sense::hover());
                let text_tone = if step == Step::Completed {
                    mix(ink, muted, 0.42)
                } else {
                    ink
                };
                let response = ui.add(
                    Label::new(
                        RichText::new(&entry.content)
                            .color(text_tone)
                            .font(font.clone()),
                    )
                    .wrap(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Label,
                        ui.is_enabled(),
                        format!("{}: {}", step.label(), entry.content),
                    )
                });
                mark.on_hover_text(step.label());
                if ui.is_rect_visible(rect) {
                    let base = match step {
                        Step::Completed => added,
                        Step::Running => ui.visuals().hyperlink_color,
                        Step::Pending | Step::AwaitingOutcome | Step::Unfinished => muted,
                    };
                    // Only a running step that is on screen keeps the clock ticking.
                    let time = (animate && step == Step::Running)
                        .then(|| design::motion::ambient(ui))
                        .flatten();
                    let tone =
                        time.map_or(base, |time| mix(base, ink, design::loader::pulse(time)));
                    step.paint(ui, rect.center(), tone);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, Shape};
    use tiny_core::agent::acp::PlanPriority;

    #[test]
    fn finished_history_keeps_steps_inspectable_at_dock_width() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let entries = [PlanEntry {
            content: "Check the resulting behavior".into(),
            priority: PlanPriority::Medium,
            status: PlanStatus::Completed,
            id: None,
        }];
        let frame = |events| {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(280.0, 300.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    show(
                        ui,
                        &entries,
                        PlanOutcome::Finished,
                        false,
                        false,
                        (Color32::WHITE, Color32::GRAY, Color32::GREEN),
                    );
                },
            );
            let text = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        t.visual_bounding_rect().center(),
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            text
        };
        let collapsed = frame(vec![]);
        let header = collapsed
            .iter()
            .find(|(text, _)| text.starts_with("Tasks"))
            .unwrap()
            .1;
        assert!(
            !collapsed
                .iter()
                .any(|(text, _)| text == &entries[0].content)
        );
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(header),
                Event::PointerButton {
                    pos: header,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        assert!(
            frame(vec![])
                .iter()
                .any(|(text, _)| text == &entries[0].content)
        );
    }

    #[test]
    fn unfinished_steps_keep_distinct_marks_after_a_turn_ends() {
        for outcome in [
            PlanOutcome::Finished,
            PlanOutcome::Stopped,
            PlanOutcome::Failed,
            PlanOutcome::Interrupted,
        ] {
            assert!(Step::new(&PlanStatus::InProgress, outcome, false) == Step::Unfinished);
            assert!(Step::new(&PlanStatus::Pending, outcome, false) == Step::Unfinished);
            assert!(Step::new(&PlanStatus::Completed, outcome, false) == Step::Completed);
        }
        assert!(Step::new(&PlanStatus::InProgress, PlanOutcome::Active, false) == Step::Running);
        assert!(Step::new(&PlanStatus::Pending, PlanOutcome::Active, false) == Step::Pending);
        assert!(
            Step::new(&PlanStatus::InProgress, PlanOutcome::Active, true) == Step::AwaitingOutcome
        );
    }
}
