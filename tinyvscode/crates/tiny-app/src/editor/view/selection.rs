//! The text widget's cursor and selection: placing it, the menu's target, copy, cut and
//! replace as one undo step.

use std::time::Instant;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Context, Id};

use crate::editor::files::Editor;
use crate::shell::menu::{Selection, Target};

/// The text widget keeps an undo list of its own, a whole copy of the text per step. The
/// editor's [`crate::editor::history::History`] does undo (the app takes the keys before the widget
/// sees them), so the widget is left one copy.
pub(super) fn trim_widget_undo(ctx: &Context, id: Id) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state.set_undoer(egui::util::undoer::Undoer::with_settings(
        egui::util::undoer::Settings {
            max_undos: 1,
            ..Default::default()
        },
    ));
    state.store(ctx, id);
}

/// Puts the text cursor of the editor's widget at character `at` and gives it the keyboard.
pub fn put_cursor(ctx: &Context, editor: &mut Editor, at: usize) {
    set_cursor(ctx, editor, at, true);
}

/// Positions the widget and the document caret together, including before the first frame.
pub(crate) fn set_cursor(ctx: &Context, editor: &mut Editor, at: usize, focus: bool) {
    editor.cursor = Some(at);
    let id = editor
        .view
        .widget
        .unwrap_or_else(|| Id::unique(("editor-text", editor.id)));
    let local = at.saturating_sub(editor.view.sel_offset);
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(local))));
    state.store(ctx, id);
    if focus {
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
    ctx.request_repaint();
}

/// The start and end of a range of characters, in order.
pub(super) fn sorted(range: CCursorRange) -> (usize, usize) {
    let (a, b): (usize, usize) = (range.primary.index.into(), range.secondary.index.into());
    (a.min(b), a.max(b))
}

/// The line (1-based) of the character at `index`.
pub(super) fn line_at(text: &str, index: usize) -> u32 {
    let newlines = text.chars().take(index).filter(|c| *c == '\n').count();
    u32::try_from(newlines + 1).unwrap_or(u32::MAX)
}

/// What the editor's menu is opened on: the file, the lines of the selection or the caret,
/// and the selected text.
pub(super) fn editor_target(
    path: &std::path::Path,
    text: &str,
    range: Option<CCursorRange>,
) -> Target {
    let (start, end) = range.map_or((0, 0), sorted);
    let selection = (start < end).then(|| Selection {
        text: text.chars().skip(start).take(end - start).collect(),
        range: (start, end),
    });
    Target::EditorText {
        path: path.to_owned(),
        line: line_at(text, start),
        end_line: line_at(text, end),
        selection,
    }
}

/// Selects characters `start..end` of the text widget `id` and gives it the keyboard, so
/// the selection shows.
pub fn select(ctx: &Context, id: Id, start: usize, end: usize) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let range = CCursorRange::two(CCursor::new(start), CCursor::new(end));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

/// Puts the editor's selected text on the clipboard; `cut` also removes it, as one step of
/// undo. Returns the text, or `None` when nothing is selected.
pub fn copy_selection(ctx: &Context, editor: &mut Editor, cut: bool) -> Option<String> {
    let id = editor.view.widget?;
    let (start, end) = sorted(TextEditState::load(ctx, id)?.cursor.char_range()?);
    if start == end {
        return None;
    }
    let (from, to) = (editor.buf.char_to_byte(start), editor.buf.char_to_byte(end));
    let text = editor.text.get(from..to)?.to_owned();
    ctx.copy_text(text.clone());
    if cut {
        let selection = Selection {
            text: text.clone(),
            range: (start, end),
        };
        replace(ctx, editor, &selection, "").ok()?;
    }
    Some(text)
}

/// Puts `text` in place of `selection`, if the editor still holds that text there, as one
/// step of the editor's undo; the new text is left selected.
pub fn replace(
    ctx: &Context,
    editor: &mut Editor,
    selection: &Selection,
    text: &str,
) -> Result<(), &'static str> {
    let (start, end) = selection.range;
    let (from, to) = (editor.buf.char_to_byte(start), editor.buf.char_to_byte(end));
    if editor.text.get(from..to) != Some(selection.text.as_str()) {
        return Err("the selected text changed since the menu opened");
    }
    if crate::editor::files::would_exceed_editor_cap(editor.text.len(), to - from, text.len()) {
        return Err("the edit exceeds the 16 MiB editor limit");
    }
    editor.apply_byte_edit(from..to, text, Instant::now());
    if let Some(id) = editor.view.widget {
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        let end = start + text.chars().count();
        let now = CCursorRange::two(CCursor::new(start), CCursor::new(end));
        state.cursor.set_char_range(Some(now));
        state.store(ctx, id);
    }
    ctx.request_repaint();
    Ok(())
}
