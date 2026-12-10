//! Viewport-virtualized `TextEdit` for large editable buffers (`> 2,000` lines up to `16 MiB`),
//! keeping per-keystroke `Galley` layout strictly `O(viewport_rows)` (`< 1.0 ms` p95 on `4 MiB`
//! `100k`-line files) with sparse `256`-line syntax checkpoints.

mod edit;
mod gutter;

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::text::{CCursor, CCursorRange, LayoutJob};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, FontId, Frame, Id, Ui};

use crate::editor::files::Editor;
use crate::editor::highlight::{self, CodeColors, Language, State};

/// Buffers above this line count use viewport-virtualized layout instead of whole-file `Galley`s.
pub(super) const LARGE_EDITOR_MIN_LINES: usize = 2_000;
/// Buffers above this size use it too, whatever their line count: egui's text widget copies its
/// whole text several times a frame, which a few long lines of minified code make slow.
const LARGE_EDITOR_MIN_BYTES: usize = 1 << 20;

/// Whether `editor` is drawn through the viewport window rather than one whole-text widget.
pub(crate) fn is_windowed(editor: &Editor) -> bool {
    editor.buf.len_lines() > LARGE_EDITOR_MIN_LINES || editor.text.len() > LARGE_EDITOR_MIN_BYTES
}
/// Named geometry keeps row pitch independent of the line-number gutter width.
#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub gutter: f32,
    pub row: f32,
}

#[path = "checkpoints.rs"]
mod checkpoints;
pub use checkpoints::SparseCheckpoints;

/// The last window laid out, by what it depends on: a frame that changes none of it (the caret
/// blinking, the pointer moving) reuses it instead of coloring the window's lines again.
#[derive(Default)]
pub struct WindowGalley(Option<(WindowKey, Arc<egui::Galley>)>);

#[derive(PartialEq)]
struct WindowKey {
    text: u64,
    semantic: u64,
    first_line: usize,
    wrap: u32,
    row: u32,
    atlas: u64,
    scale: u32,
    state: State,
    font: FontId,
    colors: CodeColors,
    language: Option<usize>,
}

impl WindowGalley {
    fn get(
        &mut self,
        ui: &Ui,
        window_text: &str,
        (start_state, language): (State, Option<&Arc<Language>>),
        semantic: (&crate::lsp::semantic::SemanticState, Option<u64>, usize),
        (font, colors): (&FontId, &CodeColors),
        (row_h, wrap_w): (f32, f32),
    ) -> Arc<egui::Galley> {
        let key = WindowKey {
            text: super::hash_str(window_text),
            semantic: semantic.1.map_or(0, |hash| semantic.0.stamp(hash)),
            first_line: semantic.2,
            wrap: wrap_w.to_bits(),
            row: row_h.to_bits(),
            atlas: tiny_ui::design::long_text::atlas_epoch(ui.ctx()),
            scale: ui.ctx().pixels_per_point().to_bits(),
            state: start_state,
            font: font.clone(),
            colors: *colors,
            language: language.map(|l| Arc::as_ptr(l).addr()),
        };
        if let Some((known, galley)) = &self.0
            && *known == key
        {
            return Arc::clone(galley);
        }
        let galley = layout_semantic_window(
            ui,
            window_text,
            start_state,
            language,
            font,
            colors,
            row_h,
            wrap_w,
            semantic.1.map_or(&[][..], |hash| semantic.0.tokens(hash)),
            semantic.2,
        );
        self.0 = Some((key, Arc::clone(&galley)));
        galley
    }
}

#[expect(clippy::too_many_arguments, reason = "resolved viewport layout inputs")]
fn layout_semantic_window(
    ui: &Ui,
    window_text: &str,
    start_state: State,
    language: Option<&Arc<Language>>,
    font: &FontId,
    colors: &CodeColors,
    row_h: f32,
    wrap_w: f32,
    tokens: &[tiny_core::lsp::SemanticToken],
    first_line: usize,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_w;
    let plain_fmt = egui::TextFormat::simple(font.clone(), colors.plain);
    let mut state = start_state;
    for line in window_text.split_inclusive('\n') {
        let (code, nl) = line.strip_suffix('\n').map_or((line, ""), |c| (c, "\n"));
        state = highlight::append_line(
            &mut job,
            language.map(Arc::as_ref),
            code,
            state,
            font,
            colors,
        );
        if !nl.is_empty() {
            job.append(nl, 0.0, plain_fmt.clone());
        }
    }
    crate::lsp::semantic::overlay(&mut job, tokens, first_line, colors);
    for section in &mut job.sections {
        section.format.line_height = Some(row_h);
        section.format.valign = egui::Align::Center;
    }
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn sync_window_cursor(
    ctx: &egui::Context,
    id: Id,
    global: Option<usize>,
    start_char: usize,
    len_chars: usize,
) {
    if let Some(global_cur) = global
        && global_cur >= start_char
        && global_cur <= start_char + len_chars
        && let Some(mut st) = TextEditState::load(ctx, id)
    {
        let local_cur = global_cur - start_char;
        if st
            .cursor
            .char_range()
            .is_none_or(|r| usize::from(r.primary.index) != local_cur && r.is_empty())
        {
            st.cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(local_cur))));
            st.store(ctx, id);
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "scroll offset, viewport height, and row height are positive finite coordinates"
)]
fn viewport_line_window(
    scroll_y: f32,
    viewport_h: f32,
    row: f32,
    total_lines: usize,
) -> (usize, usize) {
    let top_line = (scroll_y.max(0.0) / row.max(1.0)) as usize;
    let vis_rows = (viewport_h.max(row) / row.max(1.0)).ceil() as usize;
    let vis_rows = vis_rows.max(1);
    // Keep a viewport of overscan on either side and move only at viewport boundaries.
    // Pixel/line wheel events within a bucket then share the same cached text layout.
    let bucket = top_line / vis_rows * vis_rows;
    let win_start = bucket
        .saturating_sub(vis_rows)
        .min(total_lines.saturating_sub(1));
    let win_end = bucket
        .saturating_add(vis_rows.saturating_mul(3))
        .min(total_lines);
    (win_start, win_end)
}

fn prepare_window_slice(
    ui: &mut Ui,
    editor: &mut Editor,
    id: Id,
    win_start: usize,
    win_end: usize,
) -> (crate::editor::buffer::WindowSlice, String) {
    let focused = ui.memory(|memory| memory.has_focus(id));
    let typed = if focused {
        crate::lsp::typed_text(ui)
    } else {
        String::new()
    };
    let mut slice = editor.buf.slice_lines(win_start..win_end);
    sync_window_cursor(
        ui.ctx(),
        id,
        editor.cursor,
        slice.start_char,
        slice.text.chars().count(),
    );
    editor.view.sel_offset = slice.start_char;
    let accepted_lsp = if let Some(chosen) = editor.view.lsp.take_keys(ui, id) {
        crate::lsp::accept_suggestion(ui.ctx(), editor, &chosen, id);
        true
    } else {
        false
    };
    if accepted_lsp || crate::editor::edit_ops::keys::take_keys(ui, editor, id, slice.start_char) {
        slice = editor
            .buf
            .slice_lines(win_start..win_end.min(editor.buf.len_lines()));
        editor.view.sel_offset = slice.start_char;
    }
    (slice, typed)
}

#[expect(
    clippy::too_many_arguments,
    clippy::cast_precision_loss,
    reason = "forwards pre-resolved theme/font/gutter/reveal parameters and f32 scroll offsets"
)]
pub(super) fn show_windowed_editor(
    ui: &mut Ui,
    editor: &mut Editor,
    id: Id,
    font: &FontId,
    colors: CodeColors,
    geometry: Geometry,
    word_wrap: bool,
    reveal: Option<(u32, bool)>,
) {
    let Geometry { gutter, row } = geometry;
    let total_lines = editor.buf.len_lines().max(1);
    let area = scroll_area(editor, row, word_wrap, reveal);

    let scrolled = area.show_viewport(ui, |ui, viewport| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (win_start, win_end) =
            viewport_line_window(viewport.min.y, viewport.height(), row, total_lines);

        let top_spacer_h = (win_start as f32) * row;
        let bot_spacer_h = (total_lines.saturating_sub(win_end) as f32) * row;
        if top_spacer_h > 0.0 {
            ui.allocate_space(egui::vec2(1.0, top_spacer_h));
        }

        let (slice, typed) = prepare_window_slice(ui, editor, id, win_start, win_end);
        let orig_slice = slice.text.clone();
        let mut win_text = slice.text;
        let win_chars = win_text.chars().count();
        sync_window_cursor(ui.ctx(), id, editor.cursor, slice.start_char, win_chars);

        let language = editor.language.clone();
        let start_state = editor.view.sparse_checkpoints.state_at_line(
            &editor.buf,
            editor.revision,
            win_start,
            language.as_ref(),
        );
        let wrap_w = if word_wrap {
            (ui.available_width() - gutter).max(80.0)
        } else {
            f32::INFINITY
        };
        let viewport = ui.clip_rect();

        ui.horizontal_top(|ui| {
            gutter::paint_window_gutter(
                ui,
                win_start,
                win_end - win_start,
                Geometry { gutter, row },
                font,
                &colors,
                &mut editor.view.debug_marks,
            );

            let text_hash = crate::editor::find::find_key(editor);
            let semantic = &editor.view.lsp.semantic;
            let window_galley = &mut editor.view.window_galley;
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                window_galley.get(
                    ui,
                    buf.as_str(),
                    (start_state, language.as_ref()),
                    (
                        semantic,
                        (buf.as_str() == orig_slice).then_some(text_hash),
                        win_start,
                    ),
                    (font, &colors),
                    (row, if word_wrap { wrap_w } else { wrap }),
                )
            };
            let output = egui::TextEdit::multiline(&mut win_text)
                .id(id)
                .code_editor()
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY)
                .layouter(&mut layouter)
                .show(ui);
            editor.view.widget = Some(id);

            if let Some(r) = output.cursor_range {
                editor.cursor = Some(slice.start_char + usize::from(r.primary.index));
            }
            let changed = output.response.changed() && win_text != orig_slice;
            if changed {
                edit::apply_window_diff(editor, slice.start_byte, &orig_slice, &win_text);
            }
            crate::lsp::windowed_after(
                ui,
                editor,
                &output,
                viewport,
                &typed,
                (slice.start_char, win_chars, changed),
            );
        });

        if bot_spacer_h > 0.0 {
            ui.allocate_space(egui::vec2(1.0, bot_spacer_h));
        }
    });

    let clamped = scrolled.state.clamped_offset();
    editor.view.last_scroll_y = clamped.y;
    editor.view.lsp.scrolled(clamped);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod geometry_tests;

#[expect(
    clippy::cast_precision_loss,
    reason = "editor line indices become display coordinates"
)]
fn scroll_area(
    editor: &mut Editor,
    row: f32,
    word_wrap: bool,
    reveal: Option<(u32, bool)>,
) -> egui::ScrollArea {
    let mut area = if word_wrap {
        tiny_ui::scroll::vertical()
    } else {
        tiny_ui::scroll::both()
    }
    .id_salt(("editor", editor.id))
    .auto_shrink(false);

    if let Some(y) = editor.view.restore_scroll_y.take() {
        area = area.vertical_scroll_offset(y);
    }
    if let Some((line1, _)) = reveal {
        let y = (line1.saturating_sub(1) as f32) * row;
        area = area.vertical_scroll_offset(y);
        editor.view.last_scroll_y = y;
    }

    area
}
