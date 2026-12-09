//! What the editor view does with the pop-ups around its text widget.

use std::time::Instant;

use eframe::egui::{self, Context, Id, Ui};

use crate::editor::files::Editor;
use crate::editor::view::select;

/// The text typed into the focused widget this frame.
pub(crate) fn typed_text(ui: &Ui) -> String {
    ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    })
}

/// Whether the primary button is pressed, held or released with Cmd over the editor, where
/// it goes to a definition.
pub(crate) fn command_click(ui: &Ui, lsp: &crate::lsp::State, viewport: egui::Rect) -> bool {
    lsp.wants_command_click()
        && ui.input(|input| {
            let pointer = &input.pointer;
            input.modifiers.command
                && (pointer.primary_pressed()
                    || pointer.primary_down()
                    || pointer.primary_released())
                && pointer
                    .interact_pos()
                    .is_some_and(|at| viewport.contains(at))
        })
}

/// Puts the chosen suggestion in the text at the caret as one step of undo, and the caret
/// where it says.
pub(crate) fn accept_suggestion(
    ctx: &Context,
    editor: &mut Editor,
    chosen: &crate::lsp::Accept,
    widget: Id,
) {
    let Some(caret) = editor.cursor else {
        return;
    };
    if let tiny_core::lsp::Insert::Text(new_text) = &chosen.item.insert
        && chosen.item.additional_edits.is_empty()
        && chosen.start <= caret
        && caret <= editor.buf.len_chars()
    {
        let from = editor.buf.char_to_byte(chosen.start);
        let to = editor.buf.char_to_byte(caret);
        if crate::editor::files::would_exceed_editor_cap(
            editor.text.len(),
            to - from,
            new_text.len(),
        ) {
            return;
        }
        let ins_chars = new_text.chars().count();
        let inside = chosen.item.caret.unwrap_or(ins_chars).min(ins_chars);
        let next_caret = chosen.start + inside;
        editor.apply_byte_edit(from..to, new_text, Instant::now());
        editor.cursor = Some(next_caret);
        let local = next_caret.saturating_sub(editor.view.sel_offset);
        select(ctx, widget, local, local);
        ctx.request_repaint();
        return;
    }
    let Some((text, next_caret)) = crate::lsp::accept(&editor.text, chosen, caret) else {
        return;
    };
    if crate::editor::files::would_exceed_editor_cap(text.len(), 0, 0) {
        return;
    }
    editor.text = text;
    editor.changed(Instant::now());
    editor.cursor = Some(next_caret);
    let local = next_caret.saturating_sub(editor.view.sel_offset);
    select(ctx, widget, local, local);
    ctx.request_repaint();
}

/// Runs post-frame LSP pop-up, wave, and Error Lens passes for a viewport-windowed large editor.
pub(crate) fn windowed_after(
    ui: &mut Ui,
    editor: &mut Editor,
    output: &egui::text_edit::TextEditOutput,
    viewport: egui::Rect,
    typed: &str,
    (char_offset, window_chars, changed): (usize, usize, bool),
) {
    let Some(id) = editor.view.widget else {
        return;
    };
    let text_hash = crate::editor::find::find_key(editor);
    let fence = editor
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let drawn = crate::lsp::Drawn {
        editor: editor.id,
        widget: id,
        text: &editor.text,
        buf: Some(&editor.buf),
        char_offset,
        window_chars,
        text_hash,
        layout: editor.revision.wrapping_add(1),
        galley: &output.galley,
        origin: output.galley_pos,
        viewport,
        caret: editor.cursor,
        changed,
        typed,
        fence,
        path: &editor.path,
    };
    if let Some(chosen) = editor.view.lsp.after(ui, &drawn) {
        accept_suggestion(ui.ctx(), editor, &chosen, id);
    }
}
