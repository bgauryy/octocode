//! Code folding by indentation. A folded region's lines stay in the text and in the galley,
//! laid out with no height and no color, so every character offset the widget, the language
//! server and the decorations use stays the same; only the rows disappear. The caret landing
//! inside a folded region unfolds it.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use eframe::egui::{self, Color32, FontId, Galley, Pos2, TextFormat, Ui};

use crate::editor::highlight::{self, CodeColors, Language, State};
use crate::editor::indent::leading_columns;

/// How far an edit may move a folded header before the fold is dropped.
const FOLLOW_LINES: usize = 64;

/// One folded region: lines `header + 1 ..= end` (0-based) are hidden.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Fold {
    header: usize,
    end: usize,
    /// The header line's text, to follow it when lines above it change.
    text: String,
}

/// The folded regions of one editor.
#[derive(Debug, Default)]
pub struct Folds {
    folds: Vec<Fold>,
    revision: u64,
}

/// The last line (0-based) of the region `header` opens: the lines after it indented deeper,
/// without trailing blank lines. `None` when the next non-blank line is not deeper.
fn region(lines: &[&str], header: usize) -> Option<usize> {
    let base = leading_columns(lines.get(header)?)?;
    let mut end = None;
    for (index, line) in lines.iter().enumerate().skip(header + 1) {
        match leading_columns(line) {
            None => {}
            Some(cols) if cols > base => end = Some(index),
            Some(_) => break,
        }
    }
    end
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.folds.is_empty()
    }

    /// A value that changes whenever the folds do, for the galley's cache key.
    pub fn key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.folds.hash(&mut hasher);
        hasher.finish()
    }

    /// Folds the innermost region holding line `line` (0-based), or the one it opens; its
    /// header line, or `None` when no region holds it or it is folded already.
    pub fn fold_at(&mut self, text: &str, line: usize) -> Option<usize> {
        let lines: Vec<&str> = text.split('\n').collect();
        let found = (0..=line.min(lines.len().saturating_sub(1)))
            .rev()
            .filter_map(|header| Some((header, region(&lines, header)?)))
            .find(|(header, end)| *header == line || (*header < line && line <= *end));
        let (header, end) = found?;
        if self.folds.iter().any(|f| f.header == header) {
            return None;
        }
        self.folds.retain(|f| !(f.header > header && f.end <= end));
        self.folds.push(Fold {
            header,
            end,
            text: lines[header].to_owned(),
        });
        self.folds.sort_by_key(|f| f.header);
        Some(header)
    }

    /// The header of the fold whose hidden lines hold line `line`.
    pub fn header_over(&self, line: usize) -> Option<usize> {
        self.folds
            .iter()
            .find(|f| f.header < line && line <= f.end)
            .map(|f| f.header)
    }

    /// Folds every top-level region.
    pub fn fold_all(&mut self, text: &str) {
        let lines: Vec<&str> = text.split('\n').collect();
        self.folds.clear();
        let mut header = 0;
        while header < lines.len() {
            if let Some(end) = region(&lines, header) {
                self.folds.push(Fold {
                    header,
                    end,
                    text: lines[header].to_owned(),
                });
                header = end + 1;
            } else {
                header += 1;
            }
        }
    }

    /// Unfolds the region holding or opened by line `line`; `false` when none is folded there.
    pub fn unfold_at(&mut self, line: usize) -> bool {
        let before = self.folds.len();
        self.folds.retain(|f| !(f.header <= line && line <= f.end));
        self.folds.len() != before
    }

    pub fn unfold_all(&mut self) {
        self.folds.clear();
    }

    /// Unfolds a region whose hidden lines hold line `line` (where the caret went).
    pub fn reveal(&mut self, line: usize) {
        self.folds.retain(|f| !(f.header < line && line <= f.end));
    }

    /// Follows the text after an edit (revision `revision`): a fold whose header moved finds
    /// it nearby, takes its region as it is now, and is dropped when either is gone.
    pub fn follow(&mut self, text: &str, revision: u64) {
        if self.revision == revision || self.folds.is_empty() {
            self.revision = revision;
            return;
        }
        self.revision = revision;
        let lines: Vec<&str> = text.split('\n').collect();
        self.folds.retain_mut(|fold| {
            let near = fold.header.saturating_sub(FOLLOW_LINES)..fold.header + FOLLOW_LINES;
            let found = near
                .filter(|&i| lines.get(i).is_some_and(|l| *l == fold.text))
                .min_by_key(|&i| i.abs_diff(fold.header));
            let Some(header) = found else {
                return false;
            };
            let Some(end) = region(&lines, header) else {
                return false;
            };
            fold.header = header;
            fold.end = end;
            true
        });
    }

    /// The hidden byte ranges, given each line's starting byte.
    pub fn hidden_bytes(&self, starts: &[usize], len: usize) -> Vec<Range<usize>> {
        let start_of = |line: usize| starts.get(line).copied().unwrap_or(len);
        self.folds
            .iter()
            .map(|f| start_of(f.header + 1)..start_of(f.end + 1))
            .filter(|r| r.start < r.end)
            .collect()
    }

    /// The 0-based header lines of the folds.
    pub fn headers(&self) -> impl Iterator<Item = usize> + '_ {
        self.folds.iter().map(|f| f.header)
    }
}

/// Keeps `editor`'s folds on their regions after an edit and opens the one the caret is in.
pub fn follow_editor(editor: &mut crate::editor::files::Editor) {
    if editor.view.folds.is_empty() {
        return;
    }
    editor.view.folds.follow(&editor.text, editor.revision);
    if let Some(caret) = editor.cursor {
        let line = usize::try_from(editor.buf.char_to_line(caret)).unwrap_or(1);
        editor.view.folds.reveal(line.saturating_sub(1));
    }
}

/// The format of hidden text: no height, no color.
pub fn hidden_format(font: &FontId) -> TextFormat {
    let mut format =
        TextFormat::simple(FontId::new(1.0, font.family.clone()), Color32::TRANSPARENT);
    format.line_height = Some(0.0);
    format
}

/// Whether a section is hidden text.
pub fn is_hidden(format: &TextFormat) -> bool {
    format.line_height == Some(0.0)
}

/// Appends `text[range]` to `job`, the parts inside `hidden` with [`hidden_format`].
pub fn append_split(
    job: &mut egui::text::LayoutJob,
    text: &str,
    range: Range<usize>,
    hidden: &[Range<usize>],
    shown: &TextFormat,
    font: &FontId,
) {
    let mut at = range.start;
    for cut in hidden {
        if cut.end <= at || cut.start >= range.end {
            continue;
        }
        let (from, to) = (cut.start.max(at), cut.end.min(range.end));
        if at < from {
            job.append(&text[at..from], 0.0, shown.clone());
        }
        job.append(&text[from..to], 0.0, hidden_format(font));
        at = to;
    }
    if at < range.end {
        job.append(&text[at..range.end], 0.0, shown.clone());
    }
}

/// Appends the colored lines of `text[window]`; a folded line goes in as hidden text, and the
/// lexer still runs through it (a block comment may span it).
pub fn append_window(
    job: &mut egui::text::LayoutJob,
    text: &str,
    window: Range<usize>,
    hidden: &[Range<usize>],
    mut state: State,
    language: Option<&Language>,
    (font, colors, plain): (&FontId, &CodeColors, &TextFormat),
) {
    let mut at = window.start;
    for line in text[window].split_inclusive('\n') {
        let (code, newline) = line.strip_suffix('\n').map_or((line, ""), |c| (c, "\n"));
        let folded = hidden.iter().any(|r| r.contains(&at));
        at += line.len();
        if folded {
            let mut scratch = egui::text::LayoutJob::default();
            state = highlight::append_line(&mut scratch, language, code, state, font, colors);
            job.append(line, 0.0, hidden_format(font));
            continue;
        }
        state = highlight::append_line(job, language, code, state, font, colors);
        if !newline.is_empty() {
            job.append(newline, 0.0, plain.clone());
        }
    }
}

/// A `⋯` after each folded header row.
pub fn paint_markers(
    ui: &Ui,
    galley: &Galley,
    origin: Pos2,
    row_lines: &[Option<u32>],
    folds: &Folds,
    (font, color): (&FontId, Color32),
) {
    for header in folds.headers() {
        let wanted = u32::try_from(header + 1).ok();
        let Some(index) = row_lines.iter().rposition(|l| *l == wanted) else {
            continue;
        };
        let Some(row) = galley.rows.get(index) else {
            continue;
        };
        let rect = row.rect().translate(origin.to_vec2());
        ui.painter().text(
            egui::pos2(rect.right() + font.size, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "⋯",
            font.clone(),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "fn a() {\n    one();\n\n    two();\n}\nfn b() {\n    three();\n}\n";

    #[test]
    fn a_region_is_the_deeper_lines_after_its_header_without_trailing_blanks() {
        let lines: Vec<&str> = CODE.split('\n').collect();
        assert_eq!(region(&lines, 0), Some(3));
        assert_eq!(region(&lines, 1), None);
        let mut folds = Folds::default();
        assert_eq!(
            folds.fold_at(CODE, 3),
            Some(0),
            "a line inside folds its region"
        );
        let starts: Vec<usize> = std::iter::once(0)
            .chain(CODE.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        assert_eq!(folds.hidden_bytes(&starts, CODE.len()), vec![9..32]);
        assert_eq!(&CODE[9..32], "    one();\n\n    two();\n");
        folds.reveal(2);
        assert!(folds.is_empty(), "the caret inside unfolds it");
    }

    #[test]
    fn folds_follow_their_header_and_fold_all_takes_top_level_regions() {
        let mut folds = Folds::default();
        folds.fold_all(CODE);
        assert_eq!(folds.headers().collect::<Vec<_>>(), vec![0, 5]);
        let edited = format!("// new\n{CODE}");
        folds.follow(&edited, 1);
        assert_eq!(folds.headers().collect::<Vec<_>>(), vec![1, 6]);
        // A header that is gone drops its fold.
        folds.follow(&edited.replace("fn b() {", "gone"), 2);
        assert_eq!(folds.headers().collect::<Vec<_>>(), vec![1]);
        assert!(folds.unfold_at(2));
        assert!(folds.is_empty());
    }

    #[test]
    fn hidden_rows_take_no_height() {
        let ctx = crate::look::typeface::test_context();
        let font = FontId::monospace(14.0);
        let mut job = egui::text::LayoutJob::default();
        let shown = TextFormat::simple(font.clone(), Color32::WHITE);
        append_split(
            &mut job,
            CODE,
            0..CODE.len(),
            std::slice::from_ref(&(9..32)),
            &shown,
            &font,
        );
        let mut rows = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = ui.fonts_mut(|f| f.layout_job(job.clone()));
            rows = galley.rows.iter().map(|r| r.rect().height()).collect();
        });
        output.textures_delta.clear();
        assert!(
            rows[0] > 10.0 && rows[1] < 1.0 && rows[3] < 1.0 && rows[4] > 10.0,
            "{rows:?}"
        );
    }
}
