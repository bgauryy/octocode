//! What the tree keeps in egui's memory: the selected row, the keyboard, scripted clicks.

use std::path::{Path, PathBuf};

use eframe::egui;

/// The selected row of the tree, if any.
pub fn selected(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data(|data| data.get_temp(selected_id())).flatten()
}

/// A file or folder was renamed (`to`) or deleted (`None`): the selection follows it, or
/// goes when it went.
pub fn path_moved(ctx: &egui::Context, from: &Path, to: Option<&Path>) {
    let Some(rest) = selected(ctx).and_then(|old| old.strip_prefix(from).ok().map(Path::to_owned))
    else {
        return;
    };
    let now = to.map(|to| {
        if rest.as_os_str().is_empty() {
            to.to_owned()
        } else {
            to.join(&rest)
        }
    });
    ctx.data_mut(|data| data.insert_temp(selected_id(), now));
}

/// Whether the tree has the keyboard: the last press of the pointer landed in it.
pub fn tree_focused(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp(focused_id()))
        .unwrap_or(false)
}

#[cfg(any(test, feature = "scripted"))]
/// For a scripted run: the tree treats the next frame's draw of this row as a double-click.
pub fn double_click_scripted(ctx: &egui::Context, path: &Path) {
    ctx.data_mut(|data| data.insert_temp(double_click_id(), Some(path.to_owned())));
}

/// The selected row: clicked, or the file on show, or the last "Reveal in Files View".
pub(super) fn selected_id() -> egui::Id {
    egui::Id::unique("tree-selected")
}

pub(super) fn focused_id() -> egui::Id {
    egui::Id::unique("tree-focused")
}

/// The file on show the selection last followed.
pub(super) fn followed_id() -> egui::Id {
    egui::Id::unique("tree-followed")
}

pub(super) fn double_click_id() -> egui::Id {
    egui::Id::unique("tree-double-click")
}

/// The marked row is to be scrolled into view on the next frame.
pub(super) fn scroll_to_id() -> egui::Id {
    egui::Id::unique("tree-scroll-to")
}
