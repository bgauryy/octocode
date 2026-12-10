//! The inline diff of an agent's edit: one well per file with its path, its `+N −M` and an
//! "Open diff" action, then the changed lines with their context on a green or red wash. A
//! long diff shows its first [`PREVIEW_ROWS`] rows and "Show all"; open, only the rows in
//! view are laid out. The hunks of a file are worked out once and kept with the call.
use std::sync::Arc;

use egui::{Color32, Id, Rect, Sense, Ui, vec2};
use tiny_core::{agent::acp::ToolDiff, git::LineKind};
use tiny_ui::{design, theme::tint};

use super::super::Target;
use crate::scm::diff::multi_buffer::line_hunks;

/// The rows a closed diff shows, and the tallest an open one gets before it scrolls.
const PREVIEW_ROWS: usize = 12;
const OPEN_HEIGHT: f32 = 320.0;

/// One drawn row: a line of a hunk, or the gap between two hunks.
#[derive(Clone)]
enum Row {
    Line(LineKind, String),
    Gap,
}

/// The rows of `diff` and its added and removed counts, kept under `id`.
fn rows(ui: &Ui, id: Id, diff: &ToolDiff) -> Arc<(Vec<Row>, usize, usize)> {
    let old = diff.old_text.as_deref().unwrap_or_default();
    let key = id.with(("diff-rows", &diff.path, old.len(), diff.new_text.len()));
    if let Some(rows) = ui.data(|d| d.get_temp::<Arc<(Vec<Row>, usize, usize)>>(key)) {
        return rows;
    }
    let mut out = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for (at, hunk) in line_hunks(old, &diff.new_text).into_iter().enumerate() {
        if at > 0 {
            out.push(Row::Gap);
        }
        for (kind, _, text) in hunk {
            added += usize::from(kind == LineKind::Added);
            removed += usize::from(kind == LineKind::Removed);
            out.push(Row::Line(kind, text));
        }
    }
    let rows = Arc::new((out, added, removed));
    ui.data_mut(|d| d.insert_temp(key, Arc::clone(&rows)));
    rows
}

/// Draws the diffs of one call. `(added, removed)` are the theme's diff colors.
pub(in super::super) fn show(
    ui: &mut Ui,
    id: Id,
    diffs: &[ToolDiff],
    (added, removed): (Color32, Color32),
    target: &mut Option<Target>,
) {
    for (at, diff) in diffs.iter().enumerate() {
        let id = id.with(("diff", at));
        let rows = rows(ui, id, diff);
        let (lines, plus, minus) = (&rows.0, rows.1, rows.2);
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&diff.path).monospace().small());
                ui.label(egui::RichText::new(format!("+{plus}")).small().color(added));
                ui.label(
                    egui::RichText::new(format!("−{minus}"))
                        .small()
                        .color(removed),
                );
                let muted = ui.visuals().weak_text_color();
                if super::super::action(ui, "Open diff", muted).clicked() {
                    *target = Some((diff.path.clone(), None, true));
                }
            });
            body(ui, id, lines, (added, removed));
        });
        ui.add_space(design::UNIT);
    }
}

fn body(ui: &mut Ui, id: Id, lines: &[Row], tones: (Color32, Color32)) {
    let open_key = id.with("show-all");
    let open = ui.data(|d| d.get_temp::<bool>(open_key)).unwrap_or(false);
    let row = design::SMALL_LINE;
    ui.spacing_mut().item_spacing.y = 0.0;
    if open {
        tiny_ui::scroll::vertical()
            .id_salt(id.with("all"))
            .max_height(OPEN_HEIGHT)
            .show_rows(ui, row, lines.len(), |ui, range| {
                for line in &lines[range] {
                    draw_row(ui, line, tones);
                }
            });
    } else {
        for line in lines.iter().take(PREVIEW_ROWS) {
            draw_row(ui, line, tones);
        }
    }
    if lines.len() > PREVIEW_ROWS {
        let label = if open {
            "Show less".to_owned()
        } else {
            format!("Show all · {} lines", lines.len())
        };
        let ink = ui.visuals().hyperlink_color;
        if super::super::action(ui, &label, ink).clicked() {
            ui.data_mut(|d| d.insert_temp(open_key, !open));
        }
    }
}

fn draw_row(ui: &mut Ui, line: &Row, (added, removed): (Color32, Color32)) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), design::SMALL_LINE),
        Sense::hover(),
    );
    if !ui.is_rect_visible(rect) {
        return;
    }
    let muted = ui.visuals().weak_text_color();
    let (sign, text, wash) = match line {
        Row::Gap => ("⋯", "", None),
        Row::Line(LineKind::Added, text) => ("+", text.as_str(), Some(added)),
        Row::Line(LineKind::Removed, text) => ("−", text.as_str(), Some(removed)),
        Row::Line(LineKind::Context, text) => (" ", text.as_str(), None),
    };
    if let Some(tone) = wash {
        ui.painter()
            .rect_filled(rect, 0.0, tint(tone, design::LINE_WASH));
    }
    let font = egui::FontId::monospace(design::SMALL);
    let ink = ui.visuals().text_color();
    let sign_galley =
        ui.painter()
            .layout_no_wrap(sign.to_owned(), font.clone(), wash.unwrap_or(muted));
    let y = rect.center().y - sign_galley.size().y / 2.0;
    ui.painter().galley(
        egui::pos2(rect.left() + design::UNIT, y),
        sign_galley,
        muted,
    );
    let left = rect.left() + 4.0 * design::UNIT;
    let room = Rect::from_min_max(egui::pos2(left, rect.top()), rect.max);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    ui.painter()
        .with_clip_rect(room)
        .galley(egui::pos2(left, y), galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_counts_what_it_adds_and_removes_and_parts_its_hunks() {
        let ctx = tiny_ui::typeface::test_context();
        let old = (0..40).fold(String::new(), |text, n| {
            text + "line " + &n.to_string() + "\n"
        });
        let new = old
            .replace("line 2\n", "line two\n")
            .replace("line 30\n", "");
        let diff = ToolDiff {
            path: "src/lib.rs".into(),
            old_text: Some(old.into()),
            new_text: new.into(),
        };
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rows = rows(ui, ui.make_persistent_id("t"), &diff);
            assert_eq!((rows.1, rows.2), (1, 2));
            assert_eq!(
                rows.0.iter().filter(|row| matches!(row, Row::Gap)).count(),
                1
            );
        });
        output.drop_without_applying_deltas();
    }
}
