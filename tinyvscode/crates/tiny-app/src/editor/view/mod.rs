//! The text editor: viewport-windowed syntax colors, soft wrap, find/replace, and conflict bar.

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

use crate::editor::brackets::tint_brackets_in_range;
use crate::editor::conflict;
use crate::editor::files::Editor;
use crate::editor::find::BufferFindState;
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

/// Files up to this line count color every line once; larger files color a sliding viewport
/// window (`±160` lines bucketed by `64` lines) so `450 KiB` files lay out in `< 2 ms`.
const FULL_COLOR_MAX_LINES: usize = 800;
const COLOR_WINDOW_CHUNK: usize = 64;
const COLOR_WINDOW_MARGIN: usize = 160;

type LineIndex = (u64, LanguageId, Vec<usize>, Vec<State>);

#[derive(Default)]
pub struct Cache {
    galley: Option<Box<(Key, Arc<Galley>)>>,
    row_lines: Vec<Option<u32>>,
    /// Cached per-line start [`State`] + line byte offsets for viewport-windowed syntax coloring.
    line_index: Option<Box<LineIndex>>,
    conflicts: Option<(u64, usize)>,
    pub widget: Option<Id>,
    text_hash: u64,
    layouts: u64,
    pub lsp: Box<crate::lsp::State>,
    pub last_scroll_y: f32,
    pub multi: MultiCursor,
    /// Per-file in-buffer Find & Replace state (`Cmd/Ctrl+F`, `Cmd/Ctrl+Alt+F`).
    pub find: Box<BufferFindState>,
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
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Cache {
    fn ensure_line_index(
        &mut self,
        text: &str,
        text_hash: u64,
        language: Option<&Arc<highlight::Language>>,
    ) -> (&[usize], &[State]) {
        let lang_id = LanguageId(language.cloned());
        let needs_rebuild = self
            .line_index
            .as_deref()
            .is_none_or(|(h, l, _, _)| *h != text_hash || *l != lang_id);
        if needs_rebuild {
            let mut starts = Vec::with_capacity(text.len() / 36 + 1);
            let mut states = Vec::with_capacity(starts.capacity());
            let mut offset = 0usize;
            let mut state = State::Code;
            for raw in text.split_inclusive('\n') {
                starts.push(offset);
                states.push(state);
                if let Some(lang) = language {
                    let code = raw.strip_suffix('\n').unwrap_or(raw);
                    state = lang.line(code, state).1;
                }
                offset += raw.len();
            }
            if starts.is_empty() {
                starts.push(0);
                states.push(State::Code);
            }
            self.line_index = Some(Box::new((text_hash, lang_id, starts, states)));
        }
        self.line_index
            .as_deref()
            .map_or((&[], &[]), |(_, _, st, ss)| (st.as_slice(), ss.as_slice()))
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
        let text_hash = hash_str(text);
        let row = ui.fonts_mut(|fonts| fonts.row_height(font)) + design::CODE_LEADING;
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
        };
        if let Some((known, galley)) = self.galley.as_deref()
            && *known == key
        {
            return Arc::clone(galley);
        }

        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        let plain_fmt = egui::TextFormat::simple(font.clone(), colors.plain);
        let (win_start_byte, win_end_byte, mut state) = if line_starts_len <= FULL_COLOR_MAX_LINES {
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
        if win_start_byte > 0 {
            job.append(&text[..win_start_byte], 0.0, plain_fmt.clone());
        }
        for line in text[win_start_byte..win_end_byte].split_inclusive('\n') {
            let (code, newline) = line.strip_suffix('\n').map_or((line, ""), |c| (c, "\n"));
            state = highlight::append_line(
                &mut job,
                language.map(Arc::as_ref),
                code,
                state,
                font,
                &colors,
            );
            if !newline.is_empty() {
                job.append(newline, 0.0, plain_fmt.clone());
            }
        }
        if win_end_byte < text.len() {
            job.append(&text[win_end_byte..], 0.0, plain_fmt);
        }
        let byte_window = win_start_byte..win_end_byte;

        if bracket_colorization {
            tint_brackets_in_range(&mut job, text, &colors, byte_window);
        }
        tint_conflicts(&mut job, text, &colors);
        for section in &mut job.sections {
            section.format.line_height = Some(row);
            section.format.valign = egui::Align::Center;
        }
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        self.text_hash = key.text;
        self.layouts += 1;
        self.row_lines = row_lines(&galley);
        self.galley = Some(Box::new((key, Arc::clone(&galley))));
        galley
    }

    fn conflicts(&mut self, text: &str) -> usize {
        let hash = hash_str(text);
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

    let prefs = EditorPrefs::current(ui);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut area = if prefs.word_wrap {
        ScrollArea::vertical()
    } else {
        ScrollArea::both()
    }
    .id_salt(("editor", editor.id))
    .auto_shrink(false);
    let row = ui.fonts_mut(|fonts| fonts.row_height(&font)) + design::CODE_LEADING;
    if let Some(line) = editor.scroll_to_line.take() {
        area = area.vertical_scroll_offset(lines_height(line.saturating_sub(1), row));
    }
    let gutter = gutter_width(ui, &font, editor);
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
    let text_hash = hash_str(&editor.text);
    editor.view.find.refresh(&editor.text, text_hash);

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
    let first = galley
        .rows
        .partition_point(|row| origin.y + row.rect().max.y < clip.min.y);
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
