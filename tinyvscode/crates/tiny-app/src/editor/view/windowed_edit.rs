//! Viewport-virtualized `TextEdit` for large editable buffers (`> 2,000` lines up to `16 MiB`),
//! keeping per-keystroke `Galley` layout strictly `O(viewport_rows)` (`< 1.0 ms` p95 on `4 MiB`
//! `100k`-line files) with sparse `256`-line syntax checkpoints.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::text::{CCursor, CCursorRange, LayoutJob};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, FontId, Frame, Id, ScrollArea, Ui};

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
const WINDOW_OVERSCAN_LINES: usize = 40;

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
    wrap: u32,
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
        (font, colors): (&FontId, &CodeColors),
        row_h: f32,
        wrap_w: f32,
    ) -> Arc<egui::Galley> {
        let key = WindowKey {
            text: super::hash_str(window_text),
            wrap: wrap_w.to_bits(),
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
        let galley = layout_viewport_window(
            ui,
            window_text,
            start_state,
            language,
            font,
            colors,
            row_h,
            wrap_w,
        );
        self.0 = Some((key, Arc::clone(&galley)));
        galley
    }
}

/// Lay out ONLY a viewport slice (`O(viewport_rows)`) for large editable buffers and benchmark tests.
#[expect(
    clippy::too_many_arguments,
    reason = "borrows pre-resolved theme/font/lexer-state inputs directly without wrapper allocation"
)]
pub fn layout_viewport_window(
    ui: &Ui,
    window_text: &str,
    start_state: State,
    language: Option<&Arc<Language>>,
    font: &FontId,
    colors: &CodeColors,
    row_h: f32,
    wrap_w: f32,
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
    for section in &mut job.sections {
        section.format.line_height = Some(row_h);
        section.format.valign = egui::Align::Center;
    }
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "line counts up to 16M fit smoothly in f32 pixel coordinates"
)]
fn paint_window_gutter(
    ui: &mut Ui,
    win_start: usize,
    win_line_count: usize,
    gutter: f32,
    row: f32,
    font: &FontId,
    colors: &CodeColors,
) {
    let (gutter_rect, _) = ui.allocate_exact_size(
        egui::vec2(gutter, (win_line_count as f32) * row),
        egui::Sense::hover(),
    );
    for offset in 0..win_line_count {
        let line_no = win_start + offset + 1;
        let y = gutter_rect.top() + (offset as f32 + 0.5) * row;
        ui.painter().text(
            egui::pos2(gutter_rect.right() - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            line_no.to_string(),
            font.clone(),
            colors.plain.gamma_multiply(0.55),
        );
    }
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
    let vis_rows = (viewport_h.max(400.0) / row.max(1.0)) as usize + 8;
    let win_start = top_line
        .saturating_sub(WINDOW_OVERSCAN_LINES)
        .min(total_lines - 1);
    let win_end = (top_line + vis_rows + WINDOW_OVERSCAN_LINES).clamp(win_start + 1, total_lines);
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
    gutter: f32,
    row: f32,
    word_wrap: bool,
    reveal: Option<(u32, bool)>,
) {
    let total_lines = editor.buf.len_lines().max(1);
    let mut area = if word_wrap {
        ScrollArea::vertical()
    } else {
        ScrollArea::both()
    }
    .id_salt(("editor", editor.id))
    .auto_shrink(false);

    if let Some((line1, _)) = reveal {
        let y = (line1.saturating_sub(1) as f32) * row;
        area = area.vertical_scroll_offset(y);
        editor.view.last_scroll_y = y;
    }

    let scrolled = area.show(ui, |ui| {
        let (win_start, win_end) = viewport_line_window(
            editor.view.last_scroll_y,
            ui.clip_rect().height(),
            row,
            total_lines,
        );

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
            paint_window_gutter(
                ui,
                win_start,
                win_end - win_start,
                gutter,
                row,
                font,
                &colors,
            );

            let window_galley = &mut editor.view.window_galley;
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                window_galley.get(
                    ui,
                    buf.as_str(),
                    (start_state, language.as_ref()),
                    (font, &colors),
                    row,
                    if word_wrap { wrap_w } else { wrap },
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
                apply_window_diff(editor, slice.start_byte, &orig_slice, &win_text);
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

fn apply_window_diff(editor: &mut Editor, win_start_byte: usize, old_win: &str, new_win: &str) {
    let lhs = old_win.as_bytes();
    let rhs = new_win.as_bytes();
    let mut prefix = 0usize;
    let max_p = lhs.len().min(rhs.len());
    while prefix < max_p && lhs[prefix] == rhs[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old_win.is_char_boundary(prefix) || !new_win.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_s = (lhs.len() - prefix).min(rhs.len() - prefix);
    let mut suffix = 0usize;
    while suffix < max_s && lhs[lhs.len() - 1 - suffix] == rhs[rhs.len() - 1 - suffix] {
        suffix += 1;
    }
    while suffix > 0
        && (!old_win.is_char_boundary(lhs.len() - suffix)
            || !new_win.is_char_boundary(rhs.len() - suffix))
    {
        suffix -= 1;
    }
    let global_start = win_start_byte + prefix;
    let global_end = win_start_byte + (lhs.len() - suffix);
    let replacement = &new_win[prefix..rhs.len() - suffix];
    editor.apply_byte_edit(global_start..global_end, replacement, Instant::now());
}
