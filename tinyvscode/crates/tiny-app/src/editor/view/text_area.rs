//! The text widget with its gutter, and the language server's pop-ups around it.

use std::time::Instant;

use eframe::egui::text::CCursorRange;
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::{self, FontId, Frame, Id, Ui};

use super::paint_gutter;
use super::selection::{editor_target, select, sorted};
use crate::editor::brackets::paint_active_bracket_guide;
use crate::editor::files::Editor;
use crate::editor::highlight::CodeColors;
use crate::editor::linked_tags::{LinkedAnchor, apply_after_edit, supports_linked_tags};
use crate::editor::prefs::EditorPrefs;
use crate::look::design;
use crate::shell::menu;

/// What the text area is drawn with.
pub(super) struct Text {
    pub(super) id: Id,
    pub(super) font: FontId,
    pub(super) colors: CodeColors,
    pub(super) gutter: f32,
    /// The selection before a right-click inside it, which keeps it.
    pub(super) selected_before: Option<CCursorRange>,
    pub(super) word_wrap: bool,
}

/// The height of `lines` rows of `row` points.
#[expect(
    clippy::cast_precision_loss,
    reason = "a line count is far below 2^24, where f32 stops counting exactly"
)]
pub(super) fn lines_height(lines: u32, row: f32) -> f32 {
    lines as f32 * row
}

/// The gutter: as wide as the highest line number, at least two digits.
pub(super) fn gutter_width(ui: &Ui, font: &FontId, editor: &Editor) -> f32 {
    let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(font, '0'));
    let lines = editor
        .view
        .row_lines
        .iter()
        .flatten()
        .last()
        .copied()
        .unwrap_or(1);
    let digits = lines.to_string().len().max(2);
    f32::from(u8::try_from(digits).unwrap_or(u8::MAX)) * char_w + 2.0 * f32::from(design::PAD)
}

/// The gutter and the text widget, with the language server's pop-ups around it.
pub(super) fn text_area(ui: &mut Ui, editor: &mut Editor, text: &Text) {
    let id = text.id;
    let (gutter_rect, _) =
        ui.allocate_exact_size(egui::vec2(text.gutter, 0.0), egui::Sense::hover());
    // The language server's pop-ups take their keys before the text widget does.
    let focused = ui.memory(|memory| memory.has_focus(id));
    let typed = if focused {
        crate::lsp::typed_text(ui)
    } else {
        String::new()
    };
    if let Some(chosen) = editor.view.lsp.take_keys(ui, id) {
        crate::lsp::accept_suggestion(ui.ctx(), editor, &chosen, id);
    }
    if focused {
        let _ = editor.view.multi.take_escape(ui);
    }
    let prefs = EditorPrefs::current(ui);
    let multi_snap = editor.view.multi.snapshot(ui.ctx(), id, &editor.text);
    let tag_anchor =
        (prefs.linked_editing && multi_snap.is_none() && supports_linked_tags(&editor.path))
            .then(|| LinkedAnchor::capture(&editor.text, editor.cursor))
            .flatten();
    let viewport = ui.clip_rect();
    // Cmd+click goes to a definition: the widget keeps the selection it had.
    let held = crate::lsp::command_click(ui, &editor.view.lsp, viewport)
        .then(|| TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range()));
    let language = editor.language.clone();
    let soft_wrap_w = text.word_wrap.then(|| ui.available_width().max(80.0));
    // The text and the cache are two fields of the editor, borrowed side by side.
    let cache = &mut editor.view;
    let mut layouter = |ui: &Ui, buffer: &dyn egui::TextBuffer, wrap: f32| {
        cache.galley(
            ui,
            buffer.as_str(),
            language.as_ref(),
            &text.font,
            text.colors,
            soft_wrap_w.unwrap_or(wrap),
        )
    };
    let mut output = egui::TextEdit::multiline(&mut editor.text)
        .id(id)
        .code_editor()
        .frame(Frame::NONE)
        .desired_width(f32::INFINITY)
        .min_size(ui.available_size())
        .layouter(&mut layouter)
        .show(ui);
    editor.view.widget = Some(id);
    let (number_color, caret_color) = (ui.visuals().weak_text_color(), ui.visuals().text_color());
    paint_gutter(
        ui,
        &output.galley,
        output.galley_pos,
        &editor.view.row_lines,
        gutter_rect.right() - f32::from(design::PAD),
        (&text.font, number_color, caret_color),
        editor.cursor,
    );
    keep_selection(ui, id, &mut output, text.selected_before, held);
    if let Some(range) = output.cursor_range {
        editor.cursor = Some(range.primary.index.into());
    }
    if output.response.changed() {
        apply_companion_edits(
            ui,
            id,
            editor,
            prefs,
            &typed,
            multi_snap,
            tag_anchor.as_ref(),
        );
        editor.typed(Instant::now());
    }
    if prefs.bracket_guides {
        paint_active_bracket_guide(
            ui,
            &output.galley,
            output.galley_pos,
            &editor.text,
            editor.cursor,
            &text.colors,
        );
    }
    editor
        .view
        .find
        .paint_highlights(ui, &output.galley, output.galley_pos, text.colors.ansi[2]);
    editor
        .view
        .multi
        .paint(ui, &output.galley, output.galley_pos, text.colors.ansi[3]);
    lsp_after(ui, editor, &output, viewport, &typed);
    let (body, path) = (&editor.text, &editor.path);
    let range = output.state.cursor.char_range();
    menu::attach(ui, &output.response, menu::key::editor(), || {
        editor_target(path, body, range)
    });
}

fn apply_companion_edits(
    ui: &Ui,
    id: Id,
    editor: &mut Editor,
    prefs: EditorPrefs,
    typed: &str,
    multi_snap: Option<crate::editor::multi_cursor::MultiSnapshot>,
    tag_anchor: Option<&LinkedAnchor>,
) {
    if let Some(snap) = multi_snap {
        if let Some(caret) = editor
            .view
            .multi
            .replay_edit(ui.ctx(), id, &mut editor.text, &snap)
        {
            editor.cursor = Some(caret);
        }
    } else if prefs.linked_editing
        && supports_linked_tags(&editor.path)
        && let Some(caret) = editor.cursor
        && let Some(new_caret) = apply_after_edit(&mut editor.text, caret, typed, tag_anchor)
    {
        editor.cursor = Some(new_caret);
        select(ui.ctx(), id, new_caret, new_caret);
    }
}

/// Puts back the selection the widget had when a press should not change it: a right-click
/// inside it (for the menu), or a Cmd+click (`held`). The stored range is used, as
/// `cursor_range` is only there while the widget has the keyboard.
#[expect(
    clippy::option_option,
    reason = "outer: a Cmd+click is held; inner: the selection it keeps, which may be none"
)]
fn keep_selection(
    ui: &Ui,
    id: Id,
    output: &mut TextEditOutput,
    selected_before: Option<CCursorRange>,
    held: Option<Option<CCursorRange>>,
) {
    if let (Some(before), Some(now)) = (selected_before, output.state.cursor.char_range()) {
        let (start, end) = sorted(before);
        if (start..=end).contains(&usize::from(now.primary.index)) {
            output.state.cursor.set_char_range(Some(before));
            output.state.clone().store(ui.ctx(), id);
            output.cursor_range = Some(before);
        }
    }
    if let Some(before) = held {
        output.state.cursor.set_char_range(before);
        output.state.clone().store(ui.ctx(), id);
        output.cursor_range = before;
    }
}

/// Hands what was drawn to the language server's pop-ups, and accepts a suggestion clicked
/// in their list.
fn lsp_after(
    ui: &mut Ui,
    editor: &mut Editor,
    output: &TextEditOutput,
    viewport: egui::Rect,
    typed: &str,
) {
    let Some(id) = editor.view.widget else {
        return;
    };
    let fence = editor
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let drawn = crate::lsp::Drawn {
        editor: editor.id,
        widget: id,
        text: &editor.text,
        text_hash: editor.view.text_hash,
        layout: editor.view.layouts,
        galley: &output.galley,
        origin: output.galley_pos,
        viewport,
        caret: editor.cursor,
        changed: output.response.changed(),
        typed,
        fence,
        path: &editor.path,
    };
    if let Some(chosen) = editor.view.lsp.after(ui, &drawn) {
        crate::lsp::accept_suggestion(ui.ctx(), editor, &chosen, id);
    }
}
