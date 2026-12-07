//! The text editor: syntax colors, and a bar for resolving merge conflicts.

mod bar;
mod conflicts;
mod selection;
#[cfg(test)]
mod tests;
mod text_area;

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use eframe::egui::text::{CCursor, LayoutJob};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, FontId, Galley, Id, ScrollArea, Ui};

use crate::editor::brackets::tint_brackets;
use crate::editor::conflict;
use crate::editor::files::Editor;
use crate::editor::highlight::{self, CodeColors, State};
use crate::editor::multi_cursor::MultiCursor;
use crate::editor::prefs::EditorPrefs;
use crate::editor::sticky::show_sticky_bar;
use crate::look::design;
use bar::{conflict_bar, unsaved_bar};
use conflicts::tint_conflicts;
use selection::trim_widget_undo;
pub use selection::{copy_selection, put_cursor, replace, select};
use text_area::{Text, gutter_width, lines_height, text_area};

/// What the editor remembers between frames so that an unchanged text is neither tokenized
/// nor laid out again.
#[derive(Default)]
pub struct Cache {
    /// The laid-out text, with what it was laid out for.
    galley: Option<(Key, Arc<Galley>)>,
    /// For each row of that layout, the line (1-based) it starts; `None` for the rows a long
    /// line wraps onto. Made with the layout, so the gutter does not count lines per frame.
    row_lines: Vec<Option<u32>>,
    /// The number of conflict blocks in the text with this hash.
    conflicts: Option<(u64, usize)>,
    /// The text widget, once drawn: the menu's clipboard entries give it the keyboard.
    pub widget: Option<Id>,
    /// The hash of the text last laid out, and how many layouts were made: the language
    /// server's underlines are placed again for each new one.
    text_hash: u64,
    layouts: u64,
    /// The language server's pop-ups and problem underlines (boxed: most editors keep it
    /// empty, and it would make every tab as large).
    pub lsp: Box<crate::lsp::State>,
    /// Last vertical scroll offset in points (drives Sticky Scroll scope pinning).
    pub last_scroll_y: f32,
    /// Active `Cmd+D` secondary occurrences for simultaneous editing.
    pub multi: MultiCursor,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache").finish_non_exhaustive()
    }
}

#[derive(PartialEq)]
struct Key {
    text: u64,
    wrap: u32,
    font: FontId,
    colors: CodeColors,
    language: LanguageId,
    bracket_colorization: bool,
}

/// A language by identity: the editor's language changes when the plugins load, and the
/// text is colored again. Holding the `Arc` keeps its address from being reused.
struct LanguageId(Option<Arc<highlight::Language>>);

impl PartialEq for LanguageId {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

fn hash_of(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Cache {
    fn galley(
        &mut self,
        ui: &Ui,
        text: &str,
        language: Option<&Arc<highlight::Language>>,
        font: &FontId,
        colors: CodeColors,
        wrap: f32,
    ) -> Arc<Galley> {
        let bracket_colorization = EditorPrefs::current(ui).bracket_colorization;
        let key = Key {
            text: hash_of(text),
            wrap: wrap.to_bits(),
            font: font.clone(),
            colors,
            language: LanguageId(language.cloned()),
            bracket_colorization,
        };
        if let Some((known, galley)) = &self.galley
            && *known == key
        {
            return Arc::clone(galley);
        }
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        let mut state = State::Code;
        for line in text.split_inclusive('\n') {
            let (code, newline) = match line.strip_suffix('\n') {
                Some(code) => (code, "\n"),
                None => (line, ""),
            };
            state = highlight::append_line(
                &mut job,
                language.map(Arc::as_ref),
                code,
                state,
                font,
                &colors,
            );
            if !newline.is_empty() {
                job.append(
                    newline,
                    0.0,
                    egui::TextFormat::simple(font.clone(), colors.plain),
                );
            }
        }
        if bracket_colorization {
            tint_brackets(&mut job, text, &colors);
        }
        tint_conflicts(&mut job, text, &colors);
        // The diff's line height for the same font, so the two read alike.
        let row = ui.fonts_mut(|fonts| fonts.row_height(font)) + design::CODE_LEADING;
        for section in &mut job.sections {
            section.format.line_height = Some(row);
            section.format.valign = egui::Align::Center;
        }
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        self.text_hash = key.text;
        self.layouts += 1;
        self.row_lines = row_lines(&galley);
        self.galley = Some((key, Arc::clone(&galley)));
        galley
    }

    fn conflicts(&mut self, text: &str) -> usize {
        let hash = hash_of(text);
        match self.conflicts {
            Some((known, count)) if known == hash => count,
            _ => {
                let count = conflict::blocks(text).len();
                self.conflicts = Some((hash, count));
                count
            }
        }
    }
}

/// The line each row of a layout starts, for the gutter: a row after a line break starts
/// the next line; a row a long line wrapped onto starts none.
fn row_lines(galley: &Galley) -> Vec<Option<u32>> {
    let mut line = 0u32;
    let mut starts = true;
    galley
        .rows
        .iter()
        .map(|row| {
            let this = starts.then(|| {
                line += 1;
                line
            });
            starts = row.ends_with_newline;
            this
        })
        .collect()
}

/// What the user chose in the bar of an editor whose edits could not be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDisk {
    /// Save the edits over the file that changed on disk.
    KeepMine,
    /// Take the file as it is on disk in place of the edits.
    Reload,
    /// Try the save that failed again.
    Retry,
    /// Write the file that was deleted on disk again, with the tab's text.
    Recreate,
    /// Close the tab of the file that was deleted on disk.
    Close,
}

/// Draws the editor in the rest of `ui`. Returns what the user chose in the bar of edits that
/// could not be saved, if they chose.
pub fn show(ui: &mut Ui, editor: &mut Editor) -> Option<OnDisk> {
    let colors = CodeColors::current(ui);
    let chosen = unsaved_bar(ui, editor);
    conflict_bar(ui, editor);
    ui.add_space(design::UNIT);

    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut area = ScrollArea::both()
        .id_salt(("editor", editor.id))
        .auto_shrink(false);
    let row = ui.fonts_mut(|fonts| fonts.row_height(&font)) + design::CODE_LEADING;
    if let Some(line) = editor.scroll_to_line.take() {
        area = area.vertical_scroll_offset(lines_height(line.saturating_sub(1), row));
    }
    let gutter = gutter_width(ui, &font, editor);
    let prefs = EditorPrefs::current(ui);
    if prefs.sticky_scroll {
        show_sticky_bar(ui, editor, &font, &colors, gutter, row);
        if let Some(line) = editor.scroll_to_line.take() {
            area = area.vertical_scroll_offset(lines_height(line.saturating_sub(1), row));
        }
    }
    let id = Id::unique(("editor-text", editor.id));
    if editor.view.widget.is_none() {
        trim_widget_undo(ui.ctx(), id);
    }
    // egui moves the caret to a right-click as to any press. A right-click inside the
    // selection keeps it, so the menu can cut or copy it.
    let right_press =
        ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Secondary));
    let selected_before = right_press
        .then(|| TextEditState::load(ui.ctx(), id)?.cursor.char_range())
        .flatten()
        .filter(|range| !range.is_empty());
    let text = Text {
        id,
        font,
        colors,
        gutter,
        selected_before,
    };
    let scrolled = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal_top(|ui| text_area(ui, editor, &text));
    });
    let clamped = scrolled.state.clamped_offset();
    editor.view.last_scroll_y = clamped.y;
    editor.view.lsp.scrolled(clamped);
    chosen
}

/// Releases `egui` state (`TextEditState` and scroll area state) retained for a closed tab.
pub fn release_tab_state(ctx: &egui::Context, editor_id: u64, widget: Option<Id>) {
    let text_id = widget.unwrap_or_else(|| Id::unique(("editor-text", editor_id)));
    let scroll_id = Id::unique(("editor", editor_id));
    ctx.data_mut(|data| {
        data.remove::<TextEditState>(text_id);
        data.remove::<egui::scroll_area::State>(scroll_id);
    });
}

/// Paints the line numbers of the rows in view, right-aligned at `right`; the caret's line
/// in the text color.
fn paint_gutter(
    ui: &Ui,
    galley: &Galley,
    origin: egui::Pos2,
    row_lines: &[Option<u32>],
    right: f32,
    (font, color, caret_color): (&FontId, egui::Color32, egui::Color32),
    caret: Option<usize>,
) {
    let clip = ui.clip_rect();
    // Rows are in order from the top: find the first in view instead of walking them all.
    let first = galley
        .rows
        .partition_point(|row| origin.y + row.rect().max.y < clip.min.y);
    // The line the caret is on: that of the nearest row at or above the caret's that starts
    // one (a wrapped line's rows start none).
    let caret_line = caret.and_then(|at| {
        let row = galley.layout_from_cursor(CCursor::new(at)).row;
        row_lines
            .get(..=row)?
            .iter()
            .rev()
            .flatten()
            .next()
            .copied()
    });
    let painter = ui.painter();
    for (index, row) in galley.rows.iter().enumerate().skip(first) {
        let rect = row.rect().translate(origin.to_vec2());
        if rect.min.y > clip.max.y {
            break;
        }
        let Some(line) = row_lines.get(index).copied().flatten() else {
            continue;
        };
        let on_caret = caret_line == Some(line);
        painter.text(
            egui::pos2(right, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            line.to_string(),
            font.clone(),
            if on_caret { caret_color } else { color },
        );
    }
}
