//! The names under which views attach their menus. A view and a scripted run make the same
//! key from the same data.

use std::path::Path;

use eframe::egui::Id;
use tiny_core::git::DiffKind;

/// A file or folder row of the tree.
pub fn tree(path: &Path) -> Id {
    Id::unique(("menu-tree", path))
}
pub fn tree_blank() -> Id {
    Id::unique("menu-tree-blank")
}
pub fn editor() -> Id {
    Id::unique("menu-editor")
}
pub fn tab(index: usize) -> Id {
    Id::unique(("menu-tab", index))
}
pub fn change(kind: DiffKind, path: &Path) -> Id {
    Id::unique(("menu-change", kind, path))
}
/// A section header of the Source Control list, by `Group::index`.
pub fn group(index: usize) -> Id {
    Id::unique(("menu-group", index))
}
pub fn commit(index: usize) -> Id {
    Id::unique(("menu-commit", index))
}
/// A search result, by its place in the results; `file` for the row of its file.
pub fn search(index: usize, file: bool) -> Id {
    Id::unique(("menu-search", index, file))
}
pub fn diff_line(hunk: usize, line: usize) -> Id {
    Id::unique(("menu-diff", hunk, line))
}
pub fn terminal() -> Id {
    Id::unique("menu-terminal")
}
pub fn terminal_tab(index: usize) -> Id {
    Id::unique(("menu-terminal-tab", index))
}
pub fn plugin_row(plugin: usize, view: usize, row: usize) -> Id {
    Id::unique(("menu-plugin-row", plugin, view, row))
}
pub fn plugin_status(plugin: usize, item: usize) -> Id {
    Id::unique(("menu-plugin-status", plugin, item))
}
pub fn plugin_panel(plugin: usize, view: &str) -> Id {
    Id::unique(("menu-plugin-panel", plugin, view))
}
pub fn recent(key: &str) -> Id {
    Id::unique(("menu-recent", key))
}
pub fn workspace_root(path: &Path) -> Id {
    Id::unique(("menu-workspace-root", path))
}

#[cfg(any(test, feature = "scripted"))]
/// The key a scripted run names with `TINYEDITOR_SMOKE_MENU`: `tree`, `editor`, `terminal`,
/// `file:<path>` or `folder:<path>` (a tree row), `tab:<n>`, `change:<path>`,
/// `staged:<path>`, `group:<n>`, `commit:<n>`, `search:<n>`, `diff:<hunk>:<line>` or
/// `terminal-tab:<n>`. Numbers count from 0; paths are relative to the folder.
pub fn scripted_key(spec: &str, root: &Path) -> Option<Id> {
    let (kind, argument) = spec.split_once(':').unwrap_or((spec, ""));
    let number = || argument.parse::<usize>().ok();
    Some(match kind {
        "tree" => tree_blank(),
        "editor" => editor(),
        "terminal" => terminal(),
        "file" | "folder" => tree(&root.join(argument)),
        "tab" => tab(number()?),
        "change" => change(DiffKind::Unstaged, Path::new(argument)),
        "staged" => change(DiffKind::Staged, Path::new(argument)),
        "group" => group(number()?),
        "commit" => commit(number()?),
        "search" => search(number()?, false),
        "diff" => {
            let (hunk, line) = argument.split_once(':')?;
            diff_line(hunk.parse().ok()?, line.parse().ok()?)
        }
        "terminal-tab" => terminal_tab(number()?),
        "recent" => recent(argument),
        "workspace-root" => workspace_root(Path::new(argument)),
        _ => return None,
    })
}
