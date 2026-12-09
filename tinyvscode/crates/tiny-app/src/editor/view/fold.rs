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
    entries: Vec<Fold>,
    revision: u64,
    language: Option<std::sync::Arc<Language>>,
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
    pub fn set_language(&mut self, language: Option<std::sync::Arc<Language>>) {
        self.language = language;
    }

    fn regions(&self, text: &str, lines: &[&str]) -> Vec<Option<usize>> {
        let mut regions: Vec<_> = (0..lines.len()).map(|h| region(lines, h)).collect();
        if let Some(language) = &self.language {
            let starts: Vec<_> = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            for range in tiny_core::grammar::structure::pairs(text, language) {
                let header = starts
                    .partition_point(|&s| s <= range.start)
                    .saturating_sub(1);
                let end = starts.partition_point(|&s| s < range.end).saturating_sub(1);
                if end > header {
                    regions[header] = Some(regions[header].unwrap_or(end).max(end));
                }
            }
        }
        regions
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// A value that changes whenever the folds do, for the galley's cache key.
    pub fn key(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.entries.hash(&mut hasher);
        hasher.finish()
    }

    /// Folds the innermost region holding line `line` (0-based), or the one it opens; its
    /// header line, or `None` when no region holds it or it is folded already.
    pub fn fold_at(&mut self, text: &str, line: usize) -> Option<usize> {
        let lines: Vec<&str> = text.split('\n').collect();
        let regions = self.regions(text, &lines);
        let found = (0..=line.min(lines.len().saturating_sub(1)))
            .rev()
            .filter_map(|header| Some((header, regions[header]?)))
            .find(|(header, end)| *header == line || (*header < line && line <= *end));
        let (header, end) = found?;
        if self.entries.iter().any(|f| f.header == header) {
            return None;
        }
        self.entries
            .retain(|f| !(f.header > header && f.end <= end));
        self.entries.push(Fold {
            header,
            end,
            text: lines[header].to_owned(),
        });
        self.entries.sort_by_key(|f| f.header);
        Some(header)
    }

    /// The header of the fold whose hidden lines hold line `line`.
    pub fn header_over(&self, line: usize) -> Option<usize> {
        self.entries
            .iter()
            .find(|f| f.header < line && line <= f.end)
            .map(|f| f.header)
    }

    /// Folds every top-level region.
    pub fn fold_all(&mut self, text: &str) {
        let lines: Vec<&str> = text.split('\n').collect();
        let regions = self.regions(text, &lines);
        self.entries.clear();
        let mut header = 0;
        while header < lines.len() {
            if let Some(end) = regions[header] {
                self.entries.push(Fold {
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
        let before = self.entries.len();
        self.entries
            .retain(|f| !(f.header <= line && line <= f.end));
        self.entries.len() != before
    }

    pub fn unfold_all(&mut self) {
        self.entries.clear();
    }

    /// Unfolds a region whose hidden lines hold line `line` (where the caret went).
    pub fn reveal(&mut self, line: usize) {
        self.entries.retain(|f| !(f.header < line && line <= f.end));
    }

    /// Follows the text after an edit (revision `revision`): a fold whose header moved finds
    /// it nearby, takes its region as it is now, and is dropped when either is gone.
    pub fn follow(&mut self, text: &str, revision: u64) {
        if self.revision == revision || self.entries.is_empty() {
            self.revision = revision;
            return;
        }
        self.revision = revision;
        let lines: Vec<&str> = text.split('\n').collect();
        let regions = self.regions(text, &lines);
        self.entries.retain_mut(|fold| {
            let near = fold.header.saturating_sub(FOLLOW_LINES)..fold.header + FOLLOW_LINES;
            let found = near
                .filter(|&i| lines.get(i).is_some_and(|l| *l == fold.text))
                .min_by_key(|&i| i.abs_diff(fold.header));
            let Some(header) = found else {
                return false;
            };
            let Some(end) = regions[header] else {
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
        self.entries
            .iter()
            .map(|f| start_of(f.header + 1)..start_of(f.end + 1))
            .filter(|r| r.start < r.end)
            .collect()
    }

    /// The 0-based header lines of the folds.
    pub fn headers(&self) -> impl Iterator<Item = usize> + '_ {
        self.entries.iter().map(|f| f.header)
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
mod tests;
