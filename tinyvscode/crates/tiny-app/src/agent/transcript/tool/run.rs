//! A run of finished tool calls folded into one row ("6 tool calls · Read file, Search
//! workspace"), so a long turn reads as its replies; open, it lists each call as its own
//! row. A running or failed call is never folded: it stays on show by itself.
use egui::{
    Color32, Id, Label, Sense, TextFormat, TextStyle, Ui, collapsing_header::CollapsingState,
    text::LayoutJob,
};
use tiny_core::agent::event::Outcome;

use super::super::Target;
use crate::agent::{AcpPhase, acp::ChatEntry};
use crate::shell::smoke::publish_button;
use tiny_ui::{design, icons, theme::mix};

/// The fewest finished calls in a row that fold into one.
const FOLD_FROM: usize = 2;
/// The distinct actions the folded row names before it says "and more".
const NAMED: usize = 3;

/// How many entries from the start of `entries` form a run of finished calls to fold: `0`
/// when fewer than [`FOLD_FROM`] calls in a row completed.
pub(in super::super) fn finished_run(entries: &[ChatEntry]) -> usize {
    let run = entries
        .iter()
        .take_while(|entry| matches!(entry, ChatEntry::Tool(tool) if matches!(tool.outcome, Outcome::Ok(_))))
        .count();
    if run >= FOLD_FROM { run } else { 0 }
}

/// The distinct actions of a run, in order (`Read file, Search workspace`), at most
/// [`NAMED`] of them and then how many more.
fn actions(tools: &[ChatEntry]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for entry in tools {
        if let ChatEntry::Tool(tool) = entry {
            let action = tool.title.split(" · ").next().unwrap_or_default();
            if !action.is_empty() && !seen.contains(&action) {
                seen.push(action);
            }
        }
    }
    let more = seen.len().saturating_sub(NAMED);
    let mut text = seen[..seen.len().min(NAMED)].join(", ");
    if more > 0 {
        use std::fmt::Write as _;
        let _ = write!(text, " and {more} more");
    }
    text
}

/// Draws the folded run `tools` (all [`ChatEntry::Tool`]).
pub(in super::super) fn show(
    ui: &mut Ui,
    tools: &[ChatEntry],
    scroll_id: Id,
    colors: (Color32, Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    let id = ui.make_persistent_id("tool-run");
    design::card(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        contents(ui, (id, scroll_id), tools, colors, target);
    });
}

fn contents(
    ui: &mut Ui,
    (id, scroll_id): (Id, Id),
    tools: &[ChatEntry],
    (ink, muted, added, ai): (Color32, Color32, Color32, Color32),
    target: &mut Option<Target>,
) {
    let mut fold = CollapsingState::load_with_default_open(ui.ctx(), id, true);
    let title = format!("{} tool calls", tools.len());
    // The hover fill goes under the row, so it is reserved before the row is drawn.
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let header = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let height = ui.text_style_height(&TextStyle::Body);
        let (cell, _) =
            ui.allocate_exact_size(egui::vec2(super::super::GUTTER, height), Sense::hover());
        design::chevron(ui, cell.center(), fold.is_open(), muted);
        let (cell, _) =
            ui.allocate_exact_size(egui::vec2(super::super::GUTTER, height), Sense::hover());
        let check = design::label_galley(ui, icons::CHECK, design::ICON, added, f32::INFINITY);
        design::paint_centered(ui, cell.center(), check, added);
        let font = TextStyle::Small.resolve(ui.style());
        let mut job = LayoutJob::default();
        job.append(&title, 0.0, TextFormat::simple(font.clone(), ink));
        if !fold.is_open() {
            let quiet = mix(ink, muted, 0.55);
            job.append(
                &format!("  {}", actions(tools)),
                0.0,
                TextFormat::simple(font, quiet),
            );
        }
        ui.add(Label::new(job).truncate());
        ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
    });
    let toggle = ui.interact(header.response.rect, id.with("toggle"), Sense::click());
    if toggle.hovered() {
        let fill = design::hover_fill(ui);
        let shape = egui::epaint::RectShape::filled(header.response.rect, design::RADIUS, fill);
        ui.painter().set(backdrop, shape);
    }
    design::disclosure_info(ui, &toggle, &title, fold.is_open());
    design::focus_ring(ui, &toggle);
    publish_button(ui.ctx(), "tool-run", toggle.rect);
    if toggle.clicked() {
        fold.toggle(ui);
        super::super::scroll::inspect(ui, scroll_id, id, fold.is_open());
    }
    fold.show_body_unindented(ui, |ui| {
        for (at, entry) in tools.iter().enumerate() {
            if let ChatEntry::Tool(tool) = entry {
                ui.push_id(("run-call", at), |ui| {
                    super::show(
                        ui,
                        tool,
                        (AcpPhase::Idle, false),
                        scroll_id,
                        (ink, muted, added, ai),
                        target,
                    );
                });
            }
        }
    });
    fold.store(ui.ctx());
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_core::agent::acp::ToolUpdate;

    fn call(title: &str, outcome: Outcome) -> ChatEntry {
        ChatEntry::Tool(ToolUpdate {
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            id: title.to_owned(),
            title: title.to_owned(),
            outcome,
            locations: Vec::new(),
            has_diff: false,
            request: None,
            output: None,
            diffs: Vec::new(),
            workers: None,
        })
    }

    #[test]
    fn only_two_or_more_finished_calls_in_a_row_fold() {
        let ok = || Outcome::Ok(String::new());
        let entries = [
            call("Read file · a", ok()),
            call("Read file · b", ok()),
            call("Search workspace · c", ok()),
            call("Run shell command · d", Outcome::Running),
        ];
        assert_eq!(finished_run(&entries), 3);
        assert_eq!(
            finished_run(&entries[2..]),
            0,
            "one call alone stays itself"
        );
        assert_eq!(finished_run(&entries[3..]), 0, "a running call never folds");
        assert_eq!(actions(&entries[..3]), "Read file, Search workspace");
    }
}
