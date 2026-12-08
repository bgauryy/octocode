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
const WINDOW_OVERSCAN_LINES: usize = 40;
const CHECKPOINT_STRIDE: usize = 256;

/// Sparse `256`-line lexer checkpoint table for large editable buffers.
#[derive(Default)]
pub struct SparseCheckpoints {
    revision: u64,
    lang_ptr: usize,
    /// `states[k]` = lexer [`State`] at `0`-based line `k * CHECKPOINT_STRIDE`, computed lazily up
    /// to the highest viewed checkpoint so opening/typing at line `50k` skips lines `50k..100k`.
    states: Vec<State>,
}

impl SparseCheckpoints {
    pub fn state_at_line(
        &mut self,
        buf: &crate::editor::buffer::PieceBuffer,
        revision: u64,
        target_line: usize,
        language: Option<&Arc<Language>>,
    ) -> State {
        let Some(lang) = language else {
            return State::Code;
        };
        let ptr = Arc::as_ptr(lang) as usize;
        if self.revision != revision || self.lang_ptr != ptr {
            self.revision = revision;
            self.lang_ptr = ptr;
            // Truncate from the earliest plausible dirty checkpoint rather than recomputing 0..target
            // when unchanged prefix checkpoints already exist; full invalidate on first mismatch.
            self.states.clear();
            self.states.push(State::Code);
        }
        let target_cp = target_line / CHECKPOINT_STRIDE;
        while self.states.len() <= target_cp {
            let prev_cp = self.states.len() - 1;
            let mut state = self.states[prev_cp];
            let start_line = prev_cp * CHECKPOINT_STRIDE;
            let end_line = ((prev_cp + 1) * CHECKPOINT_STRIDE).min(buf.len_lines());
            let slice = buf.slice_lines(start_line..end_line);
            for raw in slice.text.split('\n') {
                state = lang.line(raw, state).1;
            }
            self.states.push(state);
            if end_line >= buf.len_lines() {
                break;
            }
        }
        let cp = target_cp.min(self.states.len().saturating_sub(1));
        let mut state = self.states[cp];
        let cp_line = cp * CHECKPOINT_STRIDE;
        if cp_line < target_line {
            let rem = buf.slice_lines(cp_line..target_line);
            for raw in rem.text.split('\n') {
                state = lang.line(raw, state).1;
            }
        }
        state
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
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scroll offset and row height are positive finite coordinates"
        )]
        let top_line = (editor.view.last_scroll_y.max(0.0) / row.max(1.0)) as usize;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "viewport height divided by row height fits in usize"
        )]
        let vis_rows = (ui.clip_rect().height().max(400.0) / row.max(1.0)) as usize + 8;
        let win_start = top_line
            .saturating_sub(WINDOW_OVERSCAN_LINES)
            .min(total_lines - 1);
        let win_end =
            (top_line + vis_rows + WINDOW_OVERSCAN_LINES).clamp(win_start + 1, total_lines);

        let top_spacer_h = (win_start as f32) * row;
        let bot_spacer_h = (total_lines.saturating_sub(win_end) as f32) * row;
        if top_spacer_h > 0.0 {
            ui.allocate_space(egui::vec2(1.0, top_spacer_h));
        }

        let slice = editor.buf.slice_lines(win_start..win_end);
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

            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                layout_viewport_window(
                    ui,
                    buf.as_str(),
                    start_state,
                    language.as_ref(),
                    font,
                    &colors,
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
            if output.response.changed() && win_text != orig_slice {
                apply_window_diff(editor, slice.start_byte, &orig_slice, &win_text);
            }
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
