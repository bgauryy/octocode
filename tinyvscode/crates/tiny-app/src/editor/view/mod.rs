//! The text editor: viewport-windowed syntax colors, soft wrap, find/replace, and conflict bar.

mod bar;
mod conflicts;
mod debug_marks;
mod decor;
pub(crate) mod fold;
mod line_index;
mod selection;
#[cfg(test)]
mod tests;
mod text_area;
pub(crate) mod windowed_edit;

use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, FontId, Galley, Id, Ui};

use crate::editor::brackets::tint_brackets_in_range;
use crate::editor::conflict;
use crate::editor::files::Editor;
use crate::editor::find::BufferFindState;
use crate::editor::highlight::{self, CodeColors, State};
use crate::editor::multi_cursor::MultiCursor;
use crate::editor::prefs::EditorPrefs;
use crate::editor::sticky::show_sticky_bar;
use bar::{conflict_bar, unsaved_bar};
use conflicts::tint_conflicts;
pub(crate) use selection::set_cursor;
use selection::trim_widget_undo;
pub use selection::{copy_selection, put_cursor, replace, select};
use text_area::{Text, gutter_width, text_area};
use tiny_ui::design;

/// Files up to this line count color every line once; larger files color a sliding viewport
/// window (`±160` lines bucketed by `64` lines) so `450 KiB` files lay out in `< 2 ms`.
const FULL_COLOR_MAX_LINES: usize = 800;
const COLOR_WINDOW_CHUNK: usize = 64;
const COLOR_WINDOW_MARGIN: usize = 160;

type LineIndex = (u64, LanguageId, Vec<usize>, Vec<State>);
type StickyCache = ((u64, usize), Arc<Vec<crate::editor::sticky::StickyHeader>>);

#[derive(Default)]
pub struct Cache {
    pub debug_marks: debug_marks::DebugMarks,
    galley: Option<Box<(Key, Arc<Galley>)>>,
    /// The chunks the galley was joined from: an edit lays out one of them again.
    chunks: design::long_text::ChunkedLayout,
    galley_contains_source: bool,
    row_lines: Vec<Option<u32>>,
    /// Cached per-line start [`State`] + line byte offsets for viewport-windowed syntax coloring.
    line_index: Option<Box<LineIndex>>,
    conflicts: Option<(u64, usize)>,
    pub widget: Option<Id>,
    /// Where the widget's text starts in the editor's text, in characters: `0`, or the first
    /// character of the window a large file shows.
    pub sel_offset: usize,
    text_hash: u64,
    layouts: u64,
    pub lsp: Box<crate::lsp::State>,
    pub last_scroll_y: f32,
    pub restore_scroll_y: Option<f32>,
    indents: decor::Indents,
    pub multi: MultiCursor,
    /// Folded regions (files the widget holds whole, up to 2,000 lines).
    pub folds: fold::Folds,
    /// Sticky Scroll's headers for a revision and first visible line.
    pub sticky: Option<StickyCache>,
    /// Per-file in-buffer Find & Replace state (`Cmd/Ctrl+F`, `Cmd/Ctrl+Alt+F`).
    pub find: Box<BufferFindState>,
    /// Structural `Expand Selection` / `Shrink Selection` history stack.
    pub selection_stack: crate::editor::selection_expand::SelectionStack,
    /// Lazy 256-line syntax lexer checkpoints for multi-megabyte windowed editors.
    pub sparse_checkpoints: windowed_edit::SparseCheckpoints,
    pub window_galley: windowed_edit::WindowGalley,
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
    window_bucket: (usize, usize),
    folds: u64,
    semantic: u64,
}

#[derive(Clone)]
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

pub(crate) fn hash_str(text: &str) -> u64 {
    egui::epaint::util::hash(text)
}

impl Cache {
    /// Releases derived layout/galley caches while the workspace is parked off-screen.
    pub fn park(&mut self) {
        self.galley = None;
        self.chunks.clear();
        self.galley_contains_source = false;
        self.row_lines = Vec::new();
        self.line_index = None;
        self.selection_stack.clear();
        self.window_galley = windowed_edit::WindowGalley::default();
    }

    /// The hash of `text`, taken from the galley kept here when it still holds this text.
    /// After a reset of the glyph atlas that galley points into the old one, and is dropped.
    fn layout_text_hash(&mut self, ui: &Ui, text: &str) -> u64 {
        if !self.chunks.fresh(ui.ctx()) {
            self.galley = None;
        }
        // The galley already owns an immutable copy. Comparing bytes also detects in-place edits.
        self.galley
            .as_deref()
            .filter(|(_, galley)| self.galley_contains_source && galley.text() == text)
            .map_or_else(|| hash_str(text), |(key, _)| key.text)
    }

    fn galley(
        &mut self,
        ui: &Ui,
        text: &str,
        language: Option<&Arc<highlight::Language>>,
        font: &FontId,
        colors: CodeColors,
        wrap: f32,
    ) -> Arc<Galley> {
        let text_hash = self.layout_text_hash(ui, text);
        let row = design::code_row(ui, font).height;
        let (line_starts_len, window) = {
            let (starts, _) = self.ensure_line_index(text, text_hash, language);
            let total = starts.len();
            if total <= FULL_COLOR_MAX_LINES {
                (total, (0, total))
            } else {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "scroll offset and viewport height are non-negative finite pixel coordinates"
                )]
                let top_line = (self.last_scroll_y.max(0.0) / row.max(1.0)) as usize;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "viewport height divided by positive row height fits comfortably in usize"
                )]
                let vis_rows = (ui.clip_rect().height().max(400.0) / row.max(1.0)) as usize + 8;
                let start = (top_line.saturating_sub(COLOR_WINDOW_MARGIN) / COLOR_WINDOW_CHUNK)
                    * COLOR_WINDOW_CHUNK;
                let end = (((top_line + vis_rows + COLOR_WINDOW_MARGIN) / COLOR_WINDOW_CHUNK) + 1)
                    * COLOR_WINDOW_CHUNK;
                (total, (start.min(total), end.min(total)))
            }
        };
        let bracket_colorization = EditorPrefs::current(ui).bracket_colorization;
        let key = Key {
            text: text_hash,
            wrap: wrap.to_bits(),
            font: font.clone(),
            colors,
            language: LanguageId(language.cloned()),
            bracket_colorization,
            window_bucket: window,
            folds: self.folds.key(),
            semantic: self.lsp.semantic.stamp(text_hash),
        };
        if let Some((known, galley)) = self.galley.as_deref()
            && *known == key
        {
            return Arc::clone(galley);
        }

        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        let plain_fmt = egui::TextFormat::simple(font.clone(), colors.plain);
        let (win_start_byte, win_end_byte, state) = if line_starts_len <= FULL_COLOR_MAX_LINES {
            (0usize, text.len(), State::Code)
        } else {
            let (starts, states) = self
                .line_index
                .as_deref()
                .map_or((&[][..], &[][..]), |(_, _, st, ss)| {
                    (st.as_slice(), ss.as_slice())
                });
            (
                starts.get(window.0).copied().unwrap_or(0),
                starts.get(window.1).copied().unwrap_or(text.len()),
                states.get(window.0).copied().unwrap_or(State::Code),
            )
        };
        let hidden = self.hidden_bytes(text.len());
        fold::append_split(&mut job, text, 0..win_start_byte, &hidden, &plain_fmt, font);
        fold::append_window(
            &mut job,
            text,
            win_start_byte..win_end_byte,
            &hidden,
            state,
            language.map(Arc::as_ref),
            (font, &colors, &plain_fmt),
        );
        fold::append_split(
            &mut job,
            text,
            win_end_byte..text.len(),
            &hidden,
            &plain_fmt,
            font,
        );
        let byte_window = win_start_byte..win_end_byte;

        if bracket_colorization {
            tint_brackets_in_range(&mut job, text, &colors, byte_window);
        }
        crate::lsp::semantic::overlay(&mut job, self.lsp.semantic.tokens(text_hash), 0, &colors);
        tint_conflicts(&mut job, text, &colors);
        align_visible_sections(&mut job, row);
        let galley = self.chunks.layout(ui, job);
        self.galley_contains_source = galley.text() == text;
        self.text_hash = key.text;
        self.layouts += 1;
        self.row_lines = decor::row_lines(&galley);
        self.galley = Some(Box::new((key, Arc::clone(&galley))));
        galley
    }

    /// The byte ranges folded away, by the current line index.
    fn hidden_bytes(&self, len: usize) -> Vec<std::ops::Range<usize>> {
        match self.line_index.as_deref() {
            Some((_, _, starts, _)) if !self.folds.is_empty() => {
                self.folds.hidden_bytes(starts, len)
            }
            _ => Vec::new(),
        }
    }

    /// The height of the text as last laid out.
    fn laid_out_height(&self) -> f32 {
        self.galley
            .as_deref()
            .map_or(0.0, |(_, galley)| galley.size().y)
    }

    fn conflicts(&mut self, text: &str, revision: u64) -> usize {
        match self.conflicts {
            Some((known, count)) if known == revision => count,
            _ => {
                let count = if text.len() > (2 << 20) || !text.contains("<<<<<<<") {
                    0
                } else {
                    conflict::blocks(text).len()
                };
                self.conflicts = Some((revision, count));
                count
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDisk {
    KeepMine,
    Reload,
    Retry,
    Recreate,
    Close,
}

pub fn show(ui: &mut Ui, editor: &mut Editor) -> Option<OnDisk> {
    let colors = CodeColors::current(ui);
    let chosen = unsaved_bar(ui, editor);
    conflict_bar(ui, editor);
    crate::editor::find::show_editor_find_bar(ui, editor);
    ui.add_space(design::UNIT);

    fold::follow_editor(editor);
    let prefs = EditorPrefs::current(ui);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut area = if prefs.word_wrap {
        tiny_ui::scroll::vertical()
    } else {
        tiny_ui::scroll::both()
    }
    .id_salt(("editor", editor.id))
    .auto_shrink(false);
    if !windowed_edit::is_windowed(editor)
        && let Some(y) = editor.view.restore_scroll_y.take()
    {
        area = area.vertical_scroll_offset(y);
    }
    let row = design::code_row(ui, &font).height;
    let gutter = gutter_width(ui, &font, editor);
    if prefs.sticky_scroll {
        show_sticky_bar(ui, editor, &font, &colors, gutter, row);
    }
    // A line asked for (go to, find, definition, a sticky header) is revealed from inside
    // the scroll area, once the text is laid out; a tab's first frame jumps there at once.
    let reveal = editor
        .scroll_to_line
        .take()
        .map(|line| (line, editor.view.widget.is_none()));
    let id = Id::unique(("editor-text", editor.id));
    if editor.view.widget.is_none() {
        trim_widget_undo(ui.ctx(), id);
    }
    let key = crate::editor::find::find_key(editor);
    editor.view.find.refresh(&editor.text, key);
    if windowed_edit::is_windowed(editor) {
        windowed_edit::show_windowed_editor(
            ui,
            editor,
            id,
            &font,
            colors,
            windowed_edit::Geometry { gutter, row },
            prefs.word_wrap,
            reveal,
        );
        return chosen;
    }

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
        word_wrap: prefs.word_wrap,
        row,
        reveal,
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

pub fn release_tab_state(ctx: &egui::Context, editor_id: u64, widget: Option<Id>) {
    let text_id = widget.unwrap_or_else(|| Id::unique(("editor-text", editor_id)));
    let scroll_id = Id::unique(("editor", editor_id));
    ctx.data_mut(|data| {
        data.remove::<TextEditState>(text_id);
        data.remove::<egui::scroll_area::State>(scroll_id);
    });
}

fn align_visible_sections(job: &mut LayoutJob, row: f32) {
    for section in job
        .sections
        .iter_mut()
        .filter(|s| !fold::is_hidden(&s.format))
    {
        section.format.line_height = Some(row);
        section.format.valign = egui::Align::Center;
    }
}
