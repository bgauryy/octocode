//! The bars above the text: edits that could not be saved, and merge conflicts.

use eframe::egui::{RichText, Ui};

use super::OnDisk;
use super::conflicts::resolve_first;
use crate::editor::conflict::Keep;
use crate::editor::files::Editor;

/// The bar above an editor whose edits are not on disk: the file was deleted or changed there
/// since it was read, or the save failed. Returns what the user chose.
pub(super) fn unsaved_bar(ui: &mut Ui, editor: &Editor) -> Option<OnDisk> {
    let (message, choices): (String, &[(&str, OnDisk, &str)]) = if editor.deleted {
        (
            "Deleted on disk; the text is only in this tab.".to_owned(),
            &[
                (
                    "Save to recreate",
                    OnDisk::Recreate,
                    "Write the file again with this text",
                ),
                ("Close", OnDisk::Close, "Close the tab"),
            ],
        )
    } else if editor.disk_changed {
        (
            "Changed on disk since it was read; your edits are not saved.".to_owned(),
            &[
                (
                    "Keep mine",
                    OnDisk::KeepMine,
                    "Save your edits over the file on disk",
                ),
                (
                    "Reload from disk",
                    OnDisk::Reload,
                    "Take the file on disk; Undo brings your edits back",
                ),
            ],
        )
    } else {
        let why = editor.save_error.as_deref()?;
        (
            format!("Not saved: {why}"),
            &[("Try again", OnDisk::Retry, "Save the file again")],
        )
    };
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(message).color(ui.visuals().warn_fg_color));
        for (label, choice, meaning) in choices {
            let button = ui.small_button(*label).on_hover_text(*meaning);
            crate::shell::smoke::publish_button(ui.ctx(), label, button.rect);
            if button.clicked() {
                chosen = Some(*choice);
            }
        }
    });
    chosen
}

/// The bar of a text with merge conflicts: how many, and buttons that resolve the first.
pub(super) fn conflict_bar(ui: &mut Ui, editor: &mut Editor) {
    let conflicts = editor.view.conflicts(&editor.text, editor.revision);
    if conflicts == 0 {
        return;
    }
    ui.horizontal(|ui| {
        let count = if conflicts == 1 {
            "1 merge conflict".to_owned()
        } else {
            format!("{conflicts} merge conflicts")
        };
        ui.label(RichText::new(count).color(ui.visuals().warn_fg_color));
        ui.weak("Resolve the first with:");
        for (label, keep, meaning) in [
            (
                "Current",
                Keep::Current,
                "Keep the side of the branch you are on",
            ),
            ("Incoming", Keep::Incoming, "Keep the side being merged in"),
            (
                "Both",
                Keep::Both,
                "Keep the current side, then the incoming side",
            ),
        ] {
            let button = ui.small_button(label).on_hover_text(meaning);
            crate::shell::smoke::publish_button(ui.ctx(), label, button.rect);
            if button.clicked() {
                resolve_first(editor, keep);
            }
        }
    });
}
