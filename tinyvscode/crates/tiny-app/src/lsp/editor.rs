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
    let Some((text, caret)) = crate::lsp::accept(&editor.text, chosen, caret) else {
        return;
    };
    editor.text = text;
    editor.changed(Instant::now());
    editor.cursor = Some(caret);
    select(ctx, widget, caret, caret);
    ctx.request_repaint();
}
