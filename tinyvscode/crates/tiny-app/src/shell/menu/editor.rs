//! The entries for the editor: its text, its tabs, and a search result (a line of a file).

use std::path::Path;

use super::tree::{copy_paths, open_changes, path_with_line, relative, reveal};
use super::{Env, Item, NO_SELECTION, Section, Selection, TabShows};
use crate::app::{Action, Clip};

/// The editor's text, with the caret's line and the selection, if any.
pub(super) fn text(env: &Env, path: &Path, line: u32, selection: Option<&Selection>) -> Vec<Item> {
    let root = env.root;
    let mut list = Vec::new();
    let full = root.join(path);
    let none = selection.is_none();
    list.push(
        Item::new(Section::Clipboard, "Cut", Action::Clipboard(Clip::Cut))
            .disabled_when(none, NO_SELECTION),
    );
    list.push(
        Item::new(Section::Clipboard, "Copy", Action::Clipboard(Clip::Copy))
            .disabled_when(none, NO_SELECTION),
    );
    list.push(Item::new(
        Section::Clipboard,
        "Paste",
        Action::Clipboard(Clip::Paste),
    ));
    list.push(Item::new(
        Section::Clipboard,
        "Select All",
        Action::Clipboard(Clip::SelectAll),
    ));
    copy_paths(&mut list, root, &full);
    list.push(Item::new(
        Section::CopyAs,
        "Copy Path with Line",
        Action::CopyText(path_with_line(root, &full, line)),
    ));
    // The first line of the selection: the search box holds one line.
    let wanted = selection
        .and_then(|selection| selection.text.lines().next())
        .map(str::trim)
        .filter(|text| !text.is_empty());
    if let Some(text) = wanted {
        list.push(
            Item::new(
                Section::Find,
                "Find in Files",
                Action::SearchFor(text.to_owned()),
            )
            .command("Search: Find in Files"),
        );
    }
    list.extend(open_changes(env, &full));
    if relative(root, &full).is_some() {
        list.push(Item::new(
            Section::Reveal,
            "Reveal in Files View",
            Action::RevealInTree(full),
        ));
    }
    list
}

/// A tab of the editor strip: closing tabs, and for a file its paths and other views.
pub(super) fn tab(
    env: &Env,
    index: usize,
    count: usize,
    path: Option<&Path>,
    shows: TabShows,
) -> Vec<Item> {
    let root = env.root;
    let mut list = Vec::new();
    list.push(
        Item::new(Section::Close, "Close", Action::CloseTabAt(index)).command("View: Close Tab"),
    );
    if count > 1 {
        list.push(
            Item::new(
                Section::Close,
                "Close Others",
                Action::CloseOtherTabs(index),
            )
            .command("View: Close Other Tabs"),
        );
    }
    if index + 1 < count {
        list.push(Item::new(
            Section::Close,
            "Close to the Right",
            Action::CloseTabsToRight(index),
        ));
    }
    list.push(
        Item::new(Section::Close, "Close All", Action::CloseAllTabs)
            .command("View: Close All Tabs"),
    );
    let Some(path) = path else {
        return list;
    };
    let full = root.join(path);
    copy_paths(&mut list, root, &full);
    list.push(reveal(&full));
    if relative(root, &full).is_some() {
        list.push(Item::new(
            Section::Reveal,
            "Reveal in Files View",
            Action::RevealInTree(full.clone()),
        ));
    }
    match shows {
        TabShows::Preview => list.push(Item::new(
            Section::Open,
            "Open as Text",
            Action::OpenAsText(full),
        )),
        TabShows::Text if env.previews && crate::shell::web::is_previewed(&full) => {
            list.push(Item::new(
                Section::Open,
                "Open Preview",
                Action::OpenFile(full),
            ));
        }
        TabShows::Text if env.previews && crate::app::App::has_live_preview(&full) => {
            list.push(Item::new(
                Section::Open,
                "Open Preview",
                Action::PreviewFile(full),
            ));
        }
        TabShows::Text | TabShows::Other => {}
    }
    list
}

/// A line the Search view found.
pub(super) fn search_match(root: &Path, path: &Path, line: u32, text: &str) -> Vec<Item> {
    let full = root.join(path);
    vec![
        Item::new(
            Section::Open,
            "Open",
            Action::OpenFileAt(full.clone(), line),
        ),
        Item::new(
            Section::CopyAs,
            "Copy Path with Line",
            Action::CopyText(path_with_line(root, &full, line)),
        ),
        Item::new(
            Section::CopyAs,
            "Copy Line",
            Action::CopyText(text.trim().to_owned()),
        ),
        Item::new(
            Section::CopyAs,
            "Copy Path",
            Action::CopyText(full.display().to_string()),
        )
        .command("File: Copy Path"),
    ]
}
