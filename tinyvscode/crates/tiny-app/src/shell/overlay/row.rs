//! One row of a list overlay: its label with the typed letters marked, as VS Code's palette
//! marks them, and its detail (a shortcut, "current") at the right, dimmer. Where the letters
//! are is found when the list is ranked, not on every frame.

use std::ops::Range;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Color32, CornerRadius, FontId, Ui};

use super::OverlayKind;
use tiny_ui::design;

/// How the rows are drawn on this frame.
pub(super) struct RowLook<'a> {
    pub(super) kind: &'a OverlayKind,
    /// The current branch or theme, marked at the right of its row.
    pub(super) current: Option<&'a str>,
    pub(super) text: Color32,
    pub(super) weak: Color32,
    /// The color of the typed letters.
    pub(super) marked: Color32,
    pub(super) body: FontId,
    pub(super) small: FontId,
}

/// What a row shows besides its text, made when the list is ranked.
pub(super) struct RowParts<'a> {
    /// Where a file row's name starts (after its folder).
    pub(super) name_at: usize,
    /// The command's shortcut.
    pub(super) detail: Option<&'a str>,
    /// The byte ranges of the row that the query matched.
    pub(super) marks: &'a [Range<usize>],
}

/// One row: its fill, the detail at the right and the label. Returns whether it was clicked.
pub(super) fn draw_row(
    ui: &mut Ui,
    look: &RowLook,
    row: &str,
    parts: &RowParts,
    selected: bool,
) -> bool {
    let pad = f32::from(design::PAD);
    let size = egui::vec2(ui.available_width(), design::ROW);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let radius = CornerRadius::same(design::RADIUS);
    if selected {
        ui.painter()
            .rect_filled(rect, radius, design::selected_fill(ui));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }
    // A row scrolled out of the list keeps its place and its click; its text is not laid out.
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    // At the right: a command's shortcut, or which branch or theme is the current one.
    let detail = parts
        .detail
        .or_else(|| (look.current == Some(row)).then_some("current"));
    let mut right = rect.right() - pad;
    if let Some(detail) = detail {
        // Secondary text is held to the text floor on the panel, not on the selection fill.
        let color = if selected { look.text } else { look.weak };
        let galley = design::label_galley(ui, detail, design::SMALL, color, rect.width() / 3.0);
        right -= galley.size().x;
        design::paint_left(ui, rect, right, galley);
        right -= 2.0 * design::UNIT;
    }
    let mut job = LayoutJob::default();
    let body = (look.body.clone(), look.text);
    if *look.kind == OverlayKind::Files {
        let at = parts.name_at.min(row.len());
        let name = Span::new(at..row.len(), 0.0);
        append_marked(&mut job, row, name, parts.marks, body, look.marked);
        let folder = row[..at].trim_end_matches(['/', '\\']).len();
        let folder = Span::new(0..folder, 2.0 * design::UNIT);
        let small = (look.small.clone(), look.weak);
        append_marked(&mut job, row, folder, parts.marks, small, look.marked);
    } else {
        let all = Span::new(0..row.len(), 0.0);
        append_marked(&mut job, row, all, parts.marks, body, look.marked);
    }
    let left = rect.left() + pad;
    let galley = design::one_line(ui, job, right - left);
    let cut = galley.elided;
    design::paint_left(ui, rect, left, galley);
    // A cut row shows its whole text under the pointer.
    let response = if cut {
        response.on_hover_text(row)
    } else {
        response
    };
    response.clicked()
}

/// A part of a row to append, and the gap before it.
pub(crate) struct Span {
    range: Range<usize>,
    gap: f32,
}

impl Span {
    pub(crate) fn new(range: Range<usize>, gap: f32) -> Self {
        Self { range, gap }
    }
}

/// Appends `row[span]` to `job` after the span's gap, in `font` and `color`, with the parts
/// inside `marks` in `marked`.
pub(crate) fn append_marked(
    job: &mut LayoutJob,
    row: &str,
    span: Span,
    marks: &[Range<usize>],
    (font, color): (FontId, Color32),
    marked: Color32,
) {
    let Span { range, mut gap } = span;
    let mut push = |job: &mut LayoutJob, part: Range<usize>, color| {
        if !part.is_empty() {
            job.append(
                &row[part],
                std::mem::take(&mut gap),
                TextFormat::simple(font.clone(), color),
            );
        }
    };
    let mut at = range.start;
    for mark in marks {
        let (start, end) = (mark.start.max(at), mark.end.min(range.end));
        if start >= end {
            continue;
        }
        push(job, at..start, color);
        push(job, start..end, marked);
        at = end;
    }
    push(job, at..range.end, color);
}

/// Where the words of `query` match `row`, as the ranking finds them
/// ([`crate::editor::files::best_matches`]): each word in the name after the last `/`, else
/// anywhere, else as letters in order. Sorted and without overlaps.
pub(crate) fn marks(query: &str, row: &str) -> Vec<Range<usize>> {
    let name_start = row.rfind('/').map_or(0, |slash| slash + 1);
    let mut marks: Vec<Range<usize>> = Vec::new();
    for word in query.split_whitespace() {
        if let Some(found) = find(&row[name_start..], word) {
            marks.push(found.start + name_start..found.end + name_start);
        } else if let Some(found) = find(row, word) {
            marks.push(found);
        } else {
            scattered(row, word, &mut marks);
        }
    }
    marks.sort_by_key(|mark| mark.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(marks.len());
    for mark in marks {
        match merged.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => merged.push(mark),
        }
    }
    merged
}

/// The first place `word` occurs in `text`, without regard to case.
fn find(text: &str, word: &str) -> Option<Range<usize>> {
    let wanted: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
    if wanted.is_empty() {
        return None;
    }
    text.char_indices().find_map(|(start, _)| {
        let mut need = wanted.iter();
        let mut next = need.next();
        for (at, c) in text[start..].char_indices() {
            for lower in c.to_lowercase() {
                if next != Some(&lower) {
                    return None;
                }
                next = need.next();
            }
            if next.is_none() {
                return Some(start..start + at + c.len_utf8());
            }
        }
        None
    })
}

/// The letters of `word` in order in `text`, each as its own mark.
fn scattered(text: &str, word: &str, marks: &mut Vec<Range<usize>>) {
    let mut wanted = word.chars().flat_map(char::to_lowercase).peekable();
    for (at, c) in text.char_indices() {
        let Some(&next) = wanted.peek() else {
            return;
        };
        if c.to_lowercase().eq(std::iter::once(next)) {
            marks.push(at..at + c.len_utf8());
            wanted.next();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::marks;

    #[test]
    fn the_typed_letters_are_marked_where_the_ranking_found_them() {
        // A word in the file name is marked there, not in the folder.
        assert_eq!(marks("app", "src/app/app.rs"), vec![(8..11)]);
        // Case does not matter; two words, two marks, in row order.
        assert_eq!(marks("line go", "Go to Line…"), [0..2, 6..10]);
        // Letters in order when the word is not in the row as written.
        assert_eq!(marks("gtl", "Go to Line"), [0..1, 3..4, 6..7]);
        // Overlapping words are one mark.
        assert_eq!(marks("to o", "Go to"), [1..2, 3..5]);
        // Text past ASCII is measured in bytes of the row itself.
        assert_eq!(marks("é", "café"), vec![(3..5)]);
        assert!(marks("", "anything").is_empty());
    }
}
