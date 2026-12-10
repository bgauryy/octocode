//! The text widget with its gutter, and the language server's pop-ups around it.

use std::time::Instant;

use eframe::egui::text::CCursorRange;
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::{self, FontId, Frame, Id, Ui};

use super::decor::{Decor, reveal_line};
use super::selection::{editor_target, select, sorted};
use crate::editor::brackets::paint_active_bracket_guide;
use crate::editor::files::Editor;
use crate::editor::highlight::CodeColors;
use crate::editor::linked_tags::{LinkedAnchor, apply_after_edit, supports_linked_tags};
use crate::editor::prefs::EditorPrefs;
use crate::shell::menu;
use tiny_ui::design;

/// What the text area is drawn with.
pub(super) struct Text {
    pub(super) id: Id,
    pub(super) font: FontId,
    pub(super) colors: CodeColors,
    pub(super) gutter: f32,
    /// The selection before a right-click inside it, which keeps it.
    pub(super) selected_before: Option<CCursorRange>,
    pub(super) word_wrap: bool,
    /// The height of a line of code.
    pub(super) row: f32,
    /// A line to scroll into view, and whether to jump there rather than ease.
    pub(super) reveal: Option<(u32, bool)>,
}

/// The gutter: as wide as the highest line number, at least two digits, with the gap to
/// the code.
pub(super) fn gutter_width(ui: &Ui, font: &FontId, editor: &Editor) -> f32 {
    let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(font, '0'));
    let lines = editor.buf.len_lines().max(1);
    let digits = lines.to_string().len().max(2);
    f32::from(u8::try_from(digits).unwrap_or(u8::MAX)) * char_w
        + f32::from(design::PAD)
        + design::ICON_BUTTON
        + design::GUTTER_GAP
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
    editor.view.sel_offset = 0;
    let _ = crate::editor::edit_ops::keys::take_keys(ui, editor, id, 0);
    let prefs = EditorPrefs::current(ui);
    // The snapshot copies the text, so it is taken only on a frame whose input can edit it.
    let editing = ui.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::Cut
                    | egui::Event::Ime(_)
                    | egui::Event::Key { pressed: true, .. }
            )
        })
    });
    let multi_snap = editing
        .then(|| editor.view.multi.snapshot(ui.ctx(), id, &editor.text))
        .flatten();
    let tag_anchor = (prefs.linked_editing
        && multi_snap.is_none()
        && supports_linked_tags(&editor.path))
    .then(|| LinkedAnchor::capture(&editor.text, editor.cursor, (editor.id, editor.revision)))
    .flatten();
    let viewport = ui.clip_rect();
    // Cmd+click goes to a definition: the widget keeps the selection it had.
    let held = crate::lsp::command_click(ui, &editor.view.lsp, viewport)
        .then(|| TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range()));
    let language = editor.language.clone();
    let soft_wrap_w = text.word_wrap.then(|| ui.available_width().max(80.0));
    // Past the last line the text scrolls on until that line is at the top (VS Code's
    // `scrollBeyondLastLine`); last frame's layout gives the height, a frame behind an edit.
    let (laid_out, shown) = (editor.view.laid_out_height(), viewport.height());
    let min_size = egui::vec2(ui.available_width(), shown.max(laid_out + shown - text.row));
    // The current line's fill goes under the text: its slot is taken before the text.
    let backdrop = ui.painter().add(egui::Shape::Noop);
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
    let before_click = sorted_range(ui, id);
    let mut output = egui::TextEdit::multiline(&mut editor.text)
        .id(id)
        .code_editor()
        .frame(Frame::NONE)
        .desired_width(f32::INFINITY)
        .min_size(min_size)
        .layouter(&mut layouter)
        .show(ui);
    editor.view.widget = Some(id);
    keep_selection(ui, id, &mut output, text.selected_before, held);
    if output.response.clicked()
        && ui.input(|i| i.modifiers.alt)
        && let (Some(before), Some(now)) = (before_click, sorted_range(ui, id))
    {
        editor.view.multi.add_at_click(before, now);
    }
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
    decorate(ui, editor, text, &output, (gutter_rect, viewport, backdrop));
    lsp_after(ui, editor, &output, viewport, &typed);
    let (body, path) = (&editor.text, &editor.path);
    let range = output.state.cursor.char_range();
    menu::attach(ui, &output.response, menu::key::editor(), || {
        editor_target(path, body, range)
    });
}

/// Everything drawn around and over the text once the widget is shown: line numbers, the
/// current line, indent and bracket guides, find and multi-cursor marks, and a reveal.
fn decorate(
    ui: &Ui,
    editor: &mut Editor,
    text: &Text,
    output: &TextEditOutput,
    (gutter, viewport, backdrop): (egui::Rect, egui::Rect, egui::layers::ShapeIdx),
) {
    let (galley, origin) = (&output.galley, output.galley_pos);
    let selecting = output
        .state
        .cursor
        .char_range()
        .is_some_and(|range| !range.is_empty());
    let decor = Decor {
        galley,
        origin,
        row_lines: &editor.view.row_lines,
        font: &text.font,
        numbers_right: gutter.right() - design::GUTTER_GAP,
        caret: editor.cursor,
        selecting: selecting || !editor.view.multi.ranges.is_empty(),
        span: (
            output.response.rect.left(),
            output.response.rect.right().max(viewport.right()),
        ),
    };
    // The indents are of the text as laid out, which an edit this frame has not reached yet.
    decor.paint(
        ui,
        &mut editor.view.indents,
        (galley.text(), editor.view.text_hash),
        backdrop,
    );
    for (row, line) in galley.rows.iter().zip(&editor.view.row_lines) {
        if let Some(line) = line {
            let rect = egui::Rect::from_min_max(
                egui::pos2(gutter.left(), origin.y + row.min_y()),
                egui::pos2(gutter.left() + design::ICON_BUTTON, origin.y + row.max_y()),
            );
            editor.view.debug_marks.row(ui, rect, *line);
            if editor.view.debug_marks.paused == Some(*line) {
                ui.painter().set(
                    backdrop,
                    egui::Shape::rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(origin.x, rect.top()),
                            egui::pos2(viewport.right(), rect.bottom()),
                        ),
                        0,
                        design::debug_controls::execution_fill(),
                    ),
                );
            }
        }
    }
    if let Some((line, instant)) = text.reveal {
        reveal_line(ui, galley, origin, &editor.view.row_lines, line, instant);
    }
    if EditorPrefs::current(ui).bracket_guides {
        paint_active_bracket_guide(
            ui,
            galley,
            origin,
            (&editor.text, (editor.id, editor.revision)),
            editor.cursor,
            &text.colors,
        );
    }
    editor
        .view
        .find
        .paint_highlights(ui, galley, origin, text.colors.ansi[2]);
    editor
        .view
        .multi
        .paint(ui, galley, origin, text.colors.ansi[3]);
    if !editor.view.folds.is_empty() {
        let dim = ui.visuals().weak_text_color();
        crate::editor::view::fold::paint_markers(
            ui,
            galley,
            origin,
            &editor.view.row_lines,
            &editor.view.folds,
            (&text.font, dim),
        );
    }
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

/// The widget's selection, lowest end first.
fn sorted_range(ui: &Ui, id: Id) -> Option<(usize, usize)> {
    let range = TextEditState::load(ui.ctx(), id)?.cursor.char_range()?;
    Some(sorted(range))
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
        buf: Some(&editor.buf),
        char_offset: 0,
        window_chars: usize::MAX,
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
