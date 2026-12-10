//! Inline tool activity and independent disclosures for the public request and output.
use egui::{
    Color32, Id, Rect, Sense, TextStyle, Ui, Vec2, collapsing_header::CollapsingState, vec2,
};
use tiny_core::agent::{
    acp::{ToolStatus, ToolUpdate},
    event::Outcome,
};

use super::Target;
use crate::agent::AcpPhase;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, icons};

/// The side of a running tool's arc: the height of its title's capitals and a little more.
const ARC: f32 = 13.0;
mod diff;
mod label;
mod receipt;
pub(super) mod run;
mod swarm;
mod trim;
use receipt::Receipt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Running,
    Queued,
    Waiting,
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
            Self::Queued => ("Pending", icons::MORE, muted),
            Self::Waiting => ("Approval pending", icons::MORE, ui.visuals().warn_fg_color),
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
    state: (AcpPhase, bool),
    scroll_id: Id,
    colors: (Color32, Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    // No box: a tool is one quiet row that opens in place; its receipts sit in wells.
    contents(ui, tool, state, scroll_id, colors, target);
}

fn contents(
    ui: &mut Ui,
    tool: &ToolUpdate,
    (phase, live): (AcpPhase, bool),
    scroll_id: Id,
    (ink, muted, added, ai): (Color32, Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    let status = if phase == AcpPhase::Busy && !live && tool.outcome == Outcome::Running {
        Status::Waiting
    } else if phase == AcpPhase::Busy
        && tool.outcome == Outcome::Running
        && tool.metadata.status == Some(ToolStatus::Pending)
    {
        Status::Queued
    } else {
        Status::from_outcome(&tool.outcome, phase)
    };
    // A call keeps its disclosure and clock when the containing batch grows around it.
    let id = scroll_id.with(("tool-card", &tool.id));
    // A failure first seen in history offers its details immediately.
    let failed = status == Status::Failed;
    let mut disclosure = CollapsingState::load_with_default_open(ui.ctx(), id, failed);
    let elapsed = super::clock::seconds(ui, id, status == Status::Running);
    let (label, glyph, tone) = status.appearance(ui, added, muted);
    // Agent work in progress is the agent's violet; a finished call keeps only its green
    // check in the gutter, so a long list of calls is not a column of pills.
    let tone = if status == Status::Running { ai } else { tone };
    // A running call says so with its turning mark and its clock; a pill is kept for the
    // outcomes that need reading (failed, denied, unknown, waiting).
    let pill = !matches!(status, Status::Completed | Status::Running);
    ui.spacing_mut().indent = super::GUTTER;
    let header = ui.horizontal(|ui| {
        // The chevron in the gutter cell every activity row opens with, so the chevrons of
        // reasoning, tasks and tools stand in one column.
        let height = ui.text_style_height(&TextStyle::Body);
        let (cell, _) = ui.allocate_exact_size(vec2(super::GUTTER, height), Sense::hover());
        design::chevron(ui, cell.center(), disclosure.is_open(), muted);
        let gap = design::UNIT * 1.5;
        ui.spacing_mut().item_spacing.x = 0.0;
        // A turn that waits for the person's answer stands still: nothing is running.
        let running = status == Status::Running && live;
        mark(ui, running, glyph, tone);
        // The outcome sits at the right in a pill of its tone, after how long the call ran;
        // the title takes the room before them.
        let clock = elapsed.map(|secs| clock_galley(ui, secs, muted));
        let clock_width = clock.as_ref().map_or(0.0, |g| g.size().x + gap);
        let pill_width = f32::from(u8::from(pill)) * design::status_pill_width(ui, "", label);
        let status_width = pill_width + clock_width;
        let title_width = (ui.available_width() - status_width - gap).max(0.0);
        ui.scope(|ui| {
            ui.set_max_width(title_width);
            label::show(ui, tool, (ink, muted));
            ui.response()
                .on_hover_text(match tool.metadata.name.as_deref() {
                    Some(name) => format!("Tool call: {name} · {}", tool.id),
                    None => format!("Tool call: {}", tool.id),
                });
        });
        let spare = (ui.available_width() - status_width).max(gap);
        ui.add_space(spare);
        if let Some(clock) = clock {
            let (cell, _) = ui.allocate_exact_size(clock.size(), Sense::hover());
            ui.painter().galley(cell.min, clock, muted);
            ui.add_space(gap);
            if running {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        if pill {
            design::status_pill(ui, "", label, tone);
        }
    });
    let toggle = ui.interact(header.response.rect, id.with("toggle"), Sense::click());
    design::disclosure_info(
        ui,
        &toggle,
        &format!("{} · {label}", tool.title),
        disclosure.is_open(),
    );
    design::focus_ring(ui, &toggle);
    publish_button(ui.ctx(), &format!("acp-call:{}", tool.id), toggle.rect);
    if toggle.clicked() {
        disclosure.toggle(ui);
        super::scroll::inspect(ui, scroll_id, id, disclosure.is_open());
    }
    parts(
        ui,
        tool,
        (id, scroll_id),
        status == Status::Running,
        &mut disclosure,
        (muted, added, ai),
        target,
    );
    disclosure.store(ui.ctx());
}

/// What a call holds under its row: a swarm's subagents (on show while they run, folded with
/// the call once done), the diffs of an edit, and the request and result receipts.
fn parts(
    ui: &mut Ui,
    tool: &ToolUpdate,
    (id, scroll_id): (Id, Id),
    running: bool,
    disclosure: &mut CollapsingState,
    (muted, added, ai): (Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    let tones = swarm::Tones {
        ai,
        done: added,
        warn: ui.visuals().warn_fg_color,
        error: ui.visuals().error_fg_color,
        muted,
    };
    let workers = tool.workers.as_deref().unwrap_or_default();
    if running && !disclosure.is_open() && !workers.is_empty() {
        ui.indent("swarm-live", |ui| {
            swarm::show(ui, (id, &tool.id), workers, tones);
        });
    }
    disclosure.show_body_unindented(ui, |ui| {
        if !workers.is_empty() {
            ui.indent("swarm", |ui| {
                swarm::show(ui, (id, &tool.id), workers, tones);
            });
        }
        if !tool.diffs.is_empty() {
            let tones = (added, ui.visuals().error_fg_color);
            ui.indent("diffs", |ui| diff::show(ui, id, &tool.diffs, tones, target));
        }
        details(ui, tool, (id, scroll_id), muted, target);
    });
}

/// How long a call ran, in figures of one width so a running clock does not shake.
fn clock_galley(ui: &Ui, secs: f64, muted: Color32) -> std::sync::Arc<egui::Galley> {
    let font = egui::FontId::monospace(design::SMALL);
    ui.painter()
        .layout_no_wrap(super::clock::label(secs), font, muted)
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

fn details(
    ui: &mut Ui,
    tool: &ToolUpdate,
    (id, scroll_id): (Id, Id),
    muted: Color32,
    target: &mut Option<Target>,
) {
    ui.indent("tool-details", |ui| {
        let failure = match &tool.outcome {
            Outcome::Error(reason) if !reason.trim().is_empty() => Some(reason.as_str()),
            _ => None,
        };
        let mut receipts = [
            ("Request", "request", tool.request.as_deref()),
            ("Output", "output", tool.output.as_deref()),
            ("Error details", "failure", failure),
        ]
        .map(|(label, key, text)| text.map(|text| Receipt::new(ui, id, label, key, text)));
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
