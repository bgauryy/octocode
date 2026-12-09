//! The entries for the file tree: a file, a folder and the empty part (the folder itself),
//! and the path helpers other menus share.

use std::path::Path;

use tiny_core::git::DiffKind;

use super::{Env, Item, NO_SHELL, Section};
use crate::app::{Action, Selected};

/// The entries "copy the path" adds for a file or folder.
pub(super) fn copy_paths(list: &mut Vec<Item>, root: &Path, full: &Path) {
    list.push(
        Item::new(
            Section::CopyAs,
            "Copy Path",
            Action::CopyText(full.display().to_string()),
        )
        .command("File: Copy Path"),
    );
    if let Some(relative) = relative(root, full) {
        list.push(
            Item::new(
                Section::CopyAs,
                "Copy Relative Path",
                Action::CopyText(relative.display().to_string()),
            )
            .command("File: Copy Relative Path"),
        );
    }
}

/// `full` relative to the folder, when it is inside and not the folder itself.
pub(super) fn relative<'a>(root: &Path, full: &'a Path) -> Option<&'a Path> {
    crate::editor::fileops::relative_to(root, full)
}

/// `path:line` with the path relative to the folder when it is inside: the form quick open
/// takes and coding agents read.
pub(super) fn path_with_line(root: &Path, full: &Path, line: u32) -> String {
    format!("{}:{line}", relative(root, full).unwrap_or(full).display())
}

pub(super) fn reveal(full: &Path) -> Item {
    Item::new(
        Section::Reveal,
        "Reveal in Finder",
        Action::Reveal(full.to_owned()),
    )
    .command("File: Reveal in Finder")
}

/// "Open Changes" for a file that has changes: its diff against the index when it has one,
/// else its staged diff.
pub(super) fn open_changes(env: &Env, full: &Path) -> Option<Item> {
    let relative = relative(env.root, full)?;
    let change = env.changes.iter().find(|change| change.path == relative)?;
    let kind = if change.is_unstaged() {
        DiffKind::Unstaged
    } else {
        DiffKind::Staged
    };
    Some(Item::new(
        Section::Open,
        "Open Changes",
        Action::Select(Selected {
            change: change.clone(),
            kind,
        }),
    ))
}

/// Rename and delete, for a file or folder inside the root.
fn modify(list: &mut Vec<Item>, env: &Env, full: &Path, is_file: bool) {
    if relative(env.root, full).is_none() {
        return;
    }
    list.push(
        Item::new(Section::Modify, "Rename…", Action::Rename(full.to_owned()))
            .command("File: Rename…"),
    );
    if is_file {
        list.push(
            Item::new(
                Section::Modify,
                "Duplicate",
                Action::Duplicate(full.to_owned()),
            )
            .command("File: Duplicate"),
        );
    }
    // To the Trash it can be undone; where there is none, the app asks first.
    let title = if env.trash { "Delete" } else { "Delete…" };
    list.push(
        Item::new(
            Section::Modify,
            title,
            Action::ConfirmDelete(full.to_owned()),
        )
        .command("File: Delete"),
    );
}

/// New file, new folder and a terminal, for a folder.
fn in_folder(list: &mut Vec<Item>, env: &Env, dir: &Path) {
    list.push(
        Item::new(Section::New, "New File…", Action::NewFile(dir.to_owned()))
            .command("File: New File…"),
    );
    list.push(
        Item::new(
            Section::New,
            "New Folder…",
            Action::NewFolder(dir.to_owned()),
        )
        .command("File: New Folder…"),
    );
    list.push(
        Item::new(
            Section::Window,
            "Open in Terminal",
            Action::OpenInTerminal(dir.to_owned()),
        )
        .disabled_when(env.restricted, NO_SHELL),
    );
}

/// A file row of the tree, or any other file named by its path.
pub(super) fn file(env: &Env, path: &Path) -> Vec<Item> {
    let root = env.root;
    let mut list = Vec::new();
    let full = root.join(path);
    list.push(Item::new(
        Section::Open,
        "Open",
        Action::OpenFile(full.clone()),
    ));
    if env.previews && crate::shell::web::is_previewed(&full) {
        list.push(Item::new(
            Section::Open,
            "Open as Text",
            Action::OpenAsText(full.clone()),
        ));
    }
    list.extend(open_changes(env, &full));
    copy_paths(&mut list, root, &full);
    if let Some(name) = full.file_name() {
        list.push(Item::new(
            Section::CopyAs,
            "Copy Name",
            Action::CopyText(name.to_string_lossy().into_owned()),
        ));
    }
    modify(&mut list, env, &full, true);
    list.push(reveal(&full));
    list.push(Item::new(
        Section::Reveal,
        "Open in Default App",
        Action::OpenExternally(full),
    ));
    list
}

/// A folder row of the tree.
pub(super) fn folder(env: &Env, path: &Path) -> Vec<Item> {
    let root = env.root;
    let mut list = Vec::new();
    let full = root.join(path);
    in_folder(&mut list, env, &full);
    copy_paths(&mut list, root, &full);
    modify(&mut list, env, &full, false);
    list.push(reveal(&full));
    list
}

/// The empty part of the tree: the folder itself, which is not renamed or deleted.
pub(super) fn blank(env: &Env) -> Vec<Item> {
    let root = env.root;
    let mut list = Vec::new();
    in_folder(&mut list, env, root);
    copy_paths(&mut list, root, root);
    list.push(reveal(root));
    list
}
