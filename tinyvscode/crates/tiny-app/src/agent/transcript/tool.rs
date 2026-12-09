//! Inline tool activity and independent disclosures for the public request and output.
use egui::{
    Button, Color32, Id, Label, Margin, Rect, RichText, Sense, TextFormat, TextStyle, Ui, Vec2,
    WidgetInfo, collapsing_header::CollapsingState, text::LayoutJob, vec2,
};
use tiny_core::agent::{acp::ToolUpdate, event::Outcome};

use super::Target;
use crate::agent::AcpPhase;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, icons, theme::mix};

/// The side of a running tool's arc: the height of its title's capitals and a little more.
const ARC: f32 = 13.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Running,
    AwaitingOutcome,
    Unknown,
    Completed,
    Denied,
    Failed,
}

impl Status {
    fn from_outcome(outcome: &Outcome, phase: AcpPhase) -> Self {
        match outcome {
            Outcome::Running if phase == AcpPhase::Busy => Self::Running,
            Outcome::Running if phase == AcpPhase::Cancelling => Self::AwaitingOutcome,
            Outcome::Running | Outcome::Unconfirmed => Self::Unknown,
            Outcome::Ok(_) => Self::Completed,
            Outcome::Error(reason) if reason.contains("The user denied this tool call") => {
                Self::Denied
            }
            Outcome::Error(_) => Self::Failed,
        }
    }

    fn appearance(
        self,
        ui: &Ui,
        added: Color32,
        muted: Color32,
    ) -> (&'static str, &'static str, Color32) {
        match self {
            Self::Running => ("In progress", icons::MORE, ui.visuals().hyperlink_color),
            Self::AwaitingOutcome => ("Awaiting outcome", icons::MORE, muted),
            Self::Unknown => ("Outcome unknown", icons::MORE, ui.visuals().warn_fg_color),
            Self::Completed => ("Completed", icons::CHECK, added),
            Self::Denied => ("Denied", icons::CLOSE, ui.visuals().warn_fg_color),
            Self::Failed => ("Failed", icons::CLOSE, ui.visuals().error_fg_color),
        }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    tool: &ToolUpdate,
    (phase, live): (AcpPhase, bool),
    scroll_id: Id,
    (ink, muted, added): (Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    let status = Status::from_outcome(&tool.outcome, phase);
    let (label, glyph, tone) = status.appearance(ui, added, muted);
    ui.spacing_mut().indent = super::GUTTER;
    ui.horizontal(|ui| {
        let gap = design::UNIT * 1.5;
        ui.spacing_mut().item_spacing.x = 0.0;
        // A turn that waits for the person's answer stands still: nothing is running.
        let running = status == Status::Running && live;
        mark(ui, running, glyph, tone);
        let font = TextStyle::Small.resolve(ui.style());
        let status_width =
            ui.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font, muted).size().x);
        let title_width = (ui.available_width() - status_width - gap).max(0.0);
        ui.scope(|ui| {
            ui.set_max_width(title_width);
            title(ui, &tool.title, (ink, muted), running);
        });
        ui.add_space(gap);
        let text_tone = if matches!(status, Status::Running | Status::Denied | Status::Failed) {
            tone
        } else {
            muted
        };
        ui.label(RichText::new(label).small().color(text_tone));
    });
    if tool.request.is_some() || tool.output.is_some() || !tool.locations.is_empty() {
        details(ui, tool, scroll_id, muted, target);
    }
    if let Outcome::Error(reason) = &tool.outcome
        && status != Status::Denied
        && !reason.is_empty()
        && !reason.eq_ignore_ascii_case(label)
    {
        ui.indent("tool-error", |ui| {
            ui.add(Label::new(RichText::new(reason).small().color(tone)).wrap());
        });
    }
}

/// The mark of a tool row, centered in the gutter. A running tool's turns: the row itself
/// says the work goes on, wherever the transcript is scrolled to.
fn mark(ui: &mut Ui, running: bool, glyph: &str, tone: Color32) {
    let font = TextStyle::Body.resolve(ui.style());
    let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let (cell, _) = ui.allocate_exact_size(vec2(super::GUTTER, height), Sense::hover());
    if running {
        let arc = Rect::from_center_size(cell.center(), Vec2::splat(ARC));
        design::loader::wait_arc_in(ui, arc, tone);
    } else if ui.is_rect_visible(cell) {
        let galley = design::label_galley(ui, glyph, design::ICON, tone, f32::INFINITY);
        design::paint_centered(ui, cell.center(), galley, tone);
    }
}

/// The title of a tool row: what the tool does, then (after the first ` · `) what the call
/// is for, in a quieter ink. While the tool runs a band of light sweeps across the words,
/// as it does across the status under the conversation.
fn title(ui: &mut Ui, text: &str, (ink, muted): (Color32, Color32), running: bool) {
    let font = TextStyle::Body.resolve(ui.style());
    let (action, purpose) = text.split_once(" · ").unwrap_or((text, ""));
    let mut job = LayoutJob::default();
    job.append(action, 0.0, TextFormat::simple(font.clone(), ink));
    if !purpose.is_empty() {
        let quiet = mix(ink, muted, 0.55);
        job.append(" · ", 0.0, TextFormat::simple(font.clone(), quiet));
        job.append(purpose, 0.0, TextFormat::simple(font, quiet));
    }
    let (pos, galley, response) = Label::new(job).truncate().layout_in_ui(ui);
    if running {
        let rest = mix(muted, ink, 0.36);
        design::loader::text_sweep(ui, pos, &galley, response.rect, (rest, ink), true);
    } else if ui.is_rect_visible(response.rect) {
        ui.painter().galley(pos, galley, ink);
    }
    response.on_hover_text(text);
}

fn details(
    ui: &mut Ui,
    tool: &ToolUpdate,
    scroll_id: Id,
    muted: Color32,
    target: &mut Option<Target>,
) {
    ui.indent("tool-details", |ui| {
        let mut receipts = [
            ("Request", "request", tool.request.as_deref()),
            ("Output", "output", tool.output.as_deref()),
        ]
        .map(|(label, key, text)| text.map(|text| Receipt::new(ui, label, key, text)));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(design::UNIT, design::UNIT);
            for receipt in receipts.iter_mut().flatten() {
                receipt.toggle(ui, &tool.id, scroll_id, muted);
            }
            for (idx, (path, line)) in tool.locations.iter().enumerate() {
                let location = line.map_or_else(|| path.clone(), |n| format!("{path}:{n}"));
                let button =
                    super::action(ui, &location, muted).on_hover_text(format!("Open {location}"));
                if idx == 0 {
                    publish_button(ui.ctx(), &format!("acp-tool:{}", tool.id), button.rect);
                }
                if button.clicked() {
                    *target = Some((path.clone(), *line, tool.has_diff));
                }
            }
        });
        for receipt in receipts.iter_mut().flatten() {
            receipt.body(ui);
        }
    });
}

struct Receipt<'a> {
    label: &'static str,
    key: &'static str,
    text: &'a str,
    state: CollapsingState,
}

impl<'a> Receipt<'a> {
    fn new(ui: &Ui, label: &'static str, key: &'static str, text: &'a str) -> Self {
        let id = ui.make_persistent_id(key);
        Self {
            label,
            key,
            text,
            state: CollapsingState::load_with_default_open(ui.ctx(), id, false),
        }
    }

    fn toggle(&mut self, ui: &mut Ui, tool_id: &str, scroll_id: Id, muted: Color32) {
        let expanded = self.state.is_open();
        let arrow = if expanded {
            icons::EXPANDED
        } else {
            icons::COLLAPSED
        };
        let ink = if expanded {
            ui.visuals().text_color()
        } else {
            muted
        };
        let button = ui.add(
            Button::new(
                RichText::new(format!("{arrow} {}", self.label))
                    .small()
                    .color(ink),
            )
            .frame_when_inactive(expanded)
            .selected(expanded)
            .min_size(vec2(0., design::ROW))
            .truncate(),
        );
        if button.clicked() {
            self.state.toggle(ui);
            super::scroll::inspect(ui, scroll_id, self.state.id(), self.state.is_open());
            if self.state.is_open() {
                button.scroll_to_me(Some(egui::Align::Min));
            }
        }
        button.widget_info(|| {
            WidgetInfo::selected(
                egui::Role::Button,
                ui.is_enabled(),
                self.state.is_open(),
                self.label,
            )
        });
        design::focus_ring(ui, &button);
        publish_button(
            ui.ctx(),
            &format!("acp-{}:{tool_id}", self.key),
            button.rect,
        );
    }

    fn body(&mut self, ui: &mut Ui) {
        let label = self.label;
        let text = self.text;
        let id = self.state.id();
        self.state.show_body_unindented(ui, |ui| {
            design::card(ui)
                .inner_margin(Margin::symmetric(design::PAD, design::PAD / 2))
                .show(ui, |ui| {
                    ui.label(RichText::new(label).small().strong());
                    // The outer transcript keeps its own scroll position when details are opened.
                    egui::ScrollArea::vertical()
                        .id_salt(id)
                        .max_height(180.0)
                        .show(ui, |ui| {
                            ui.add(
                                Label::new(RichText::new(text).monospace().small())
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_stop_and_missing_final_result_have_different_labels() {
        assert_eq!(
            Status::from_outcome(&Outcome::Running, AcpPhase::Busy),
            Status::Running
        );
        assert_eq!(
            Status::from_outcome(&Outcome::Running, AcpPhase::Cancelling),
            Status::AwaitingOutcome
        );
        assert_eq!(
            Status::from_outcome(&Outcome::Running, AcpPhase::Idle),
            Status::Unknown
        );
        assert_eq!(
            Status::from_outcome(&Outcome::Unconfirmed, AcpPhase::Cancelling),
            Status::Unknown
        );
        for denied in [
            "The user denied this tool call",
            "The user denied this tool call (blocked for session)",
            "Blocked by read-only permission mode: The user denied this tool call",
        ] {
            assert_eq!(
                Status::from_outcome(&Outcome::Error(denied.into()), AcpPhase::Idle),
                Status::Denied
            );
        }
    }
}
