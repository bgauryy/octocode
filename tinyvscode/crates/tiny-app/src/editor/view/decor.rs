//! What is drawn around the text: the line numbers, the current line's fill, the indent
//! guides, and the scroll that reveals a line.
//!
//! Cost: the indent of every line is measured once per text revision ([`Indents`]); a frame
//! walks only the rows in view.

use std::ops::Range;

use eframe::egui::text::CCursor;
use eframe::egui::{self, Color32, FontId, Galley, Pos2, Rect, Stroke, Ui};

use crate::look::design;
use crate::look::theme::mix;

/// The width of a tab in columns: the monospace font's tab is four spaces (`epaint`'s
/// `FontTweak::tab_size` default).
const TAB_COLUMNS: u16 = 4;
/// The indent unit when a file shows none (no line indents deeper than the one above it).
const DEFAULT_UNIT: u16 = 4;

/// The indent of each line (in columns, tabs expanded), measured once per text revision.
#[derive(Default)]
pub(super) struct Indents {
    hash: Option<u64>,
    unit: u16,
    /// Guide count per line, `0`-based like the galley's lines.
    levels: Vec<u8>,
}

impl Indents {
    fn ensure(&mut self, text: &str, hash: u64) {
        if self.hash == Some(hash) {
            return;
        }
        let columns: Vec<Option<u16>> = text.split('\n').map(leading_columns).collect();
        self.unit = indent_unit(&columns);
        self.levels = levels(&columns, self.unit);
        self.hash = Some(hash);
    }
}

/// The leading columns of a line, or `None` when it holds only whitespace.
fn leading_columns(line: &str) -> Option<u16> {
    let mut columns = 0u16;
    for ch in line.chars() {
        match ch {
            ' ' => columns = columns.saturating_add(1),
            '\t' => columns = columns.saturating_add(TAB_COLUMNS),
            '\r' => {}
            _ => return Some(columns),
        }
    }
    None
}

/// The most common step by which a line indents deeper than the one above it (2, 3, 4 or
/// 8 columns; a one-column step is alignment, not an indent).
fn indent_unit(columns: &[Option<u16>]) -> u16 {
    let mut counts = [0usize; 9];
    let mut above = 0u16;
    for &cols in columns.iter().flatten() {
        if let Some(step) = cols.checked_sub(above)
            && let Some(count) = counts.get_mut(usize::from(step))
        {
            *count += 1;
        }
        above = cols;
    }
    [4u16, 2, 8, 3]
        .into_iter()
        .max_by_key(|&step| counts[usize::from(step)])
        .filter(|&step| counts[usize::from(step)] > 0)
        .unwrap_or(DEFAULT_UNIT)
}

/// Guides per line. A whitespace-only line takes its guides from the code around it, as VS
/// Code does: the shallower side, plus one when the two sides differ.
fn levels(columns: &[Option<u16>], unit: u16) -> Vec<u8> {
    let level = |cols: u16| u8::try_from(cols.div_ceil(unit.max(1))).unwrap_or(u8::MAX);
    let mut below = vec![0u8; columns.len()];
    let mut next = 0u8;
    for (index, cols) in columns.iter().enumerate().rev() {
        below[index] = next;
        if let Some(cols) = cols {
            next = level(*cols);
        }
    }
    let mut above = 0u8;
    columns
        .iter()
        .zip(below)
        .map(|(cols, below)| match cols {
            Some(cols) => {
                above = level(*cols);
                above
            }
            None if above == below => above,
            None => above.min(below).saturating_add(1),
        })
        .collect()
}

/// The rows of the caret's line (several when it wraps).
fn caret_rows(galley: &Galley, caret: usize) -> Range<usize> {
    let row = galley.layout_from_cursor(CCursor::new(caret)).row;
    let rows = &galley.rows;
    let mut start = row.min(rows.len().saturating_sub(1));
    while start > 0 && !rows[start - 1].ends_with_newline {
        start -= 1;
    }
    let mut end = start;
    while end + 1 < rows.len() && !rows[end].ends_with_newline {
        end += 1;
    }
    start..end + 1
}

/// What the decorations are drawn with, for one frame.
pub(super) struct Decor<'a> {
    pub(super) galley: &'a Galley,
    pub(super) origin: Pos2,
    pub(super) row_lines: &'a [Option<u32>],
    pub(super) font: &'a FontId,
    /// The right edge of the line numbers.
    pub(super) numbers_right: f32,
    pub(super) caret: Option<usize>,
    /// Whether a selection is shown, which hides the current line's fill.
    pub(super) selecting: bool,
    /// The text area's left and right edges, which the current line's fill spans.
    pub(super) span: (f32, f32),
}

impl Decor<'_> {
    /// Paints the line numbers, the indent guides, and the current line's fill into
    /// `backdrop` (a shape slot added before the text, so the fill lies under it).
    pub(super) fn paint(
        &self,
        ui: &Ui,
        indents: &mut Indents,
        text: (&str, u64),
        backdrop: egui::layers::ShapeIdx,
    ) {
        let visuals = ui.visuals();
        let (base, ink) = (visuals.extreme_bg_color, visuals.text_color());
        let caret_rows = self.caret.map(|at| caret_rows(self.galley, at));
        if let Some(rows) = caret_rows.clone().filter(|_| !self.selecting)
            && let (Some(first), Some(last)) = (
                self.galley.rows.get(rows.start),
                self.galley.rows.get(rows.end - 1),
            )
        {
            let rect = Rect::from_x_y_ranges(
                self.span.0..=self.span.1,
                self.origin.y + first.min_y()..=self.origin.y + last.max_y(),
            );
            let fill = mix(base, ink, if visuals.dark_mode { 0.06 } else { 0.04 });
            ui.painter()
                .set(backdrop, egui::Shape::rect_filled(rect, 0.0, fill));
        }
        let caret_line =
            caret_rows.and_then(|rows| self.row_lines.get(rows.start).copied().flatten());
        let visible = self.visible_rows(ui);
        self.numbers(
            ui,
            visible.clone(),
            caret_line,
            (visuals.weak_text_color(), ink),
        );
        indents.ensure(text.0, text.1);
        self.guides(
            ui,
            visible,
            indents,
            mix(base, ink, if visuals.dark_mode { 0.16 } else { 0.14 }),
        );
    }

    fn visible_rows(&self, ui: &Ui) -> Range<usize> {
        let clip = ui.clip_rect();
        let rows = &self.galley.rows;
        let first = rows.partition_point(|row| self.origin.y + row.max_y() < clip.min.y);
        let end = rows.partition_point(|row| self.origin.y + row.min_y() <= clip.max.y);
        first..end.max(first)
    }

    fn numbers(
        &self,
        ui: &Ui,
        rows: Range<usize>,
        caret_line: Option<u32>,
        (dim, active): (Color32, Color32),
    ) {
        let painter = ui.painter();
        for index in rows {
            let (Some(row), Some(Some(line))) =
                (self.galley.rows.get(index), self.row_lines.get(index))
            else {
                continue;
            };
            painter.text(
                egui::pos2(
                    self.numbers_right,
                    self.origin.y + (row.min_y() + row.max_y()) / 2.0,
                ),
                egui::Align2::RIGHT_CENTER,
                line.to_string(),
                self.font.clone(),
                if caret_line == Some(*line) {
                    active
                } else {
                    dim
                },
            );
        }
    }

    /// One 1-point line per indent level, joined across the rows in view. Guides sit at
    /// the start of each level's columns, so they never cross the line's text.
    fn guides(&self, ui: &Ui, rows: Range<usize>, indents: &Indents, color: Color32) {
        let space = ui.fonts_mut(|fonts| fonts.glyph_width(self.font, ' '));
        let step = space * f32::from(indents.unit);
        // `open[depth]`: the top of the guide at that depth, still running down.
        let mut open: Vec<f32> = Vec::new();
        let painter = ui.painter();
        let stroke = Stroke::new(1.0, color);
        let x = |depth: usize| self.origin.x + step * design::points(depth);
        let mut bottom = 0.0;
        for index in rows {
            let Some(row) = self.galley.rows.get(index) else {
                break;
            };
            // A wrapped row starts at the left edge, so its line's guides stop above it.
            let level = match self.row_lines.get(index) {
                Some(Some(line)) => indents
                    .levels
                    .get((*line as usize).saturating_sub(1))
                    .copied(),
                _ => None,
            };
            let level = usize::from(level.unwrap_or(0));
            if open.len() > level {
                for (depth, top) in open.drain(level..).enumerate() {
                    painter.vline(x(level + depth), top..=bottom, stroke);
                }
            }
            let top = self.origin.y + row.min_y();
            open.resize(level, top);
            bottom = self.origin.y + row.max_y();
        }
        for (depth, top) in open.into_iter().enumerate() {
            painter.vline(x(depth), top..=bottom, stroke);
        }
    }
}

/// Scrolls the editor so `line` (1-based) shows with a few lines around it.
pub(super) fn reveal_line(
    ui: &Ui,
    galley: &Galley,
    origin: Pos2,
    row_lines: &[Option<u32>],
    line: u32,
    instant: bool,
) {
    let Some(row) = row_lines
        .iter()
        .position(|at| *at == Some(line))
        .and_then(|index| galley.rows.get(index))
    else {
        return;
    };
    let target = Rect::from_x_y_ranges(
        origin.x..=origin.x + 1.0,
        origin.y + row.min_y()..=origin.y + row.max_y(),
    );
    let context = design::REVEAL_CONTEXT_ROWS * row.height();
    design::motion::reveal(ui, target, context, instant);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indents_follow_the_files_unit_and_bridge_blank_lines() {
        let text = "fn a() {\n  if x {\n    y();\n\n  }\n}\n";
        let columns: Vec<Option<u16>> = text.split('\n').map(leading_columns).collect();
        let unit = indent_unit(&columns);
        assert_eq!(unit, 2);
        // The blank line inside `if` keeps both guides; the closing lines step back out.
        assert_eq!(levels(&columns, unit), vec![0, 1, 2, 2, 1, 0, 0]);
    }

    #[test]
    fn tabs_count_as_one_level_and_unindented_text_has_the_default_unit() {
        let columns: Vec<Option<u16>> = "a\n\tb\n\t\tc".split('\n').map(leading_columns).collect();
        assert_eq!(levels(&columns, indent_unit(&columns)), vec![0, 1, 2]);
        let flat: Vec<Option<u16>> = "a\nb".split('\n').map(leading_columns).collect();
        assert_eq!(indent_unit(&flat), DEFAULT_UNIT);
    }
}
