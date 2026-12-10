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
    Failed,
    Unfinished,
}

impl Step {
    fn new(status: &PlanStatus, outcome: PlanOutcome, cancelling: bool) -> Self {
        match (status, outcome) {
            (PlanStatus::Completed, _) => Self::Completed,
            (PlanStatus::InProgress, PlanOutcome::Active) if cancelling => Self::AwaitingOutcome,
            (PlanStatus::InProgress, PlanOutcome::Active) => Self::Running,
            (PlanStatus::Pending, PlanOutcome::Active) => Self::Pending,
            (PlanStatus::InProgress, PlanOutcome::Failed) => Self::Failed,
            _ => Self::Unfinished,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Running => "In progress",
            Self::AwaitingOutcome => "Awaiting outcome",
            Self::Pending => "Pending",
            Self::Failed => "Failed",
            Self::Unfinished => "Unfinished",
        }
    }

    fn paint(self, ui: &Ui, center: Pos2, tone: Color32) {
        let mark = match self {
            Self::Completed => design::glyphs::StepMark::Done,
            Self::Running | Self::AwaitingOutcome => design::glyphs::StepMark::Active,
            Self::Pending => design::glyphs::StepMark::Pending,
            Self::Failed | Self::Unfinished => design::glyphs::StepMark::Skipped,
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
    (ink, muted, added, ai): (Color32, Color32, Color32, Color32),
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
    // The header's chevron fills the same gutter cell as every activity row's.
    ui.spacing_mut().icon_width = super::GUTTER;
    let mut header = LayoutJob::default();
    header.append(
        "Plan",
        0.0,
        TextFormat::simple(TextStyle::Body.resolve(ui.style()), ink),
    );
    if !status.is_empty() {
        header.append(
            status,
            0.0,
            TextFormat::simple(TextStyle::Small.resolve(ui.style()), muted),
        );
    }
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
                (ink, muted, added, ai),
            );
        });
    design::focus_ring(ui, &response.header_response);
    // Progress as a chip after the header: violet while steps remain, green once all are
    // done.
    let rect = response.header_response.rect;
    let tone = if completed == entries.len() {
        added
    } else {
        ai
    };
    let (fill, chip_ink) = design::status_colors(ui, tone);
    // The header's rectangle ends with its words: the chip goes after them.
    design::tag(
        ui,
        rect.right() + 2.0 * design::UNIT,
        rect.center().y,
        &format!("{completed}/{}", entries.len()),
        (fill, chip_ink),
        f32::INFINITY,
    );
}

fn rows(
    ui: &mut Ui,
    entries: &[PlanEntry],
    outcome: PlanOutcome,
    cancelling: bool,
    can_animate: bool,
    (ink, muted, added, ai): (Color32, Color32, Color32, Color32),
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
                        RichText::new(entry.shared_status.as_ref().map_or_else(
                            || entry.content.clone(),
                            |status| format!("{}\n{status}", entry.content),
                        ))
                        .color(text_tone)
                        .font(font.clone()),
                    )
                    .wrap(),
                );
                if let Some(reference) = &entry.task_ref {
                    response.clone().on_hover_text(format!(
                        "Shared task: {} / {}",
                        reference.scope, reference.id
                    ));
                }
                if let Some(description) = &entry.description {
                    response.clone().on_hover_text(description);
                }
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Label,
                        ui.is_enabled(),
                        format!("{}: {}", step.label(), entry.content),
                    )
                });
                mark.on_hover_text(step.label());
                if ui.is_rect_visible(rect) {
                    // A running step is the agent's violet; once done it turns green over
                    // the micro snap, a failed one red.
                    let id = ui.make_persistent_id(("step-done", &entry.content));
                    let done =
                        design::motion::ease(ui, id, step == Step::Completed, design::motion::SNAP);
                    let base = match step {
                        Step::Completed => mix(ai, added, done),
                        Step::Running => ai,
                        Step::Failed => ui.visuals().error_fg_color,
                        Step::Pending | Step::AwaitingOutcome | Step::Unfinished => muted,
                    };
                    // Only a running step that is on screen keeps the clock ticking.
                    let time = (animate && step == Step::Running)
                        .then(|| design::motion::ambient(ui))
                        .flatten();
                    let tone =
                        time.map_or(base, |time| mix(base, ink, design::loader::pulse(time)));
                    if step == Step::Running && time.is_some() {
                        // A step at work turns like every running mark, in the agent's violet.
                        let arc = egui::Rect::from_center_size(rect.center(), vec2(13.0, 13.0));
                        design::loader::wait_arc_in(ui, arc, ai);
                    } else {
                        step.paint(ui, rect.center(), tone);
                    }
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
            description: None,
            task_ref: None,
            shared_status: None,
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
                        (Color32::WHITE, Color32::GRAY, Color32::GREEN, Color32::BLUE),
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
            .find(|(text, _)| text.starts_with("Plan"))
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
            // The step a failed turn was on failed with it: it shows red, not skipped.
            let running = if outcome == PlanOutcome::Failed {
                Step::Failed
            } else {
                Step::Unfinished
            };
            assert!(Step::new(&PlanStatus::InProgress, outcome, false) == running);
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
