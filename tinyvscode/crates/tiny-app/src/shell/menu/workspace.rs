//! Context menu entries for [`Target::RecentEntry`] and [`Target::WorkspaceRoot`].

use std::path::Path;

use tiny_core::config::WorkspaceSpec;

use super::{Env, Item, NO_SHELL, Section};
use crate::app::Action;

pub(super) fn recent_entry(key: &str, spec: &WorkspaceSpec, pinned: bool) -> Vec<Item> {
    let mut list = vec![
        Item::new(Section::Open, "Open", Action::SwitchWorkspace(spec.clone())),
        Item::new(
            Section::Open,
            "Open in New Window",
            Action::OpenWorkspaceNewWindow(spec.clone()),
        ),
    ];
    if let Some(root) = spec.primary_root() {
        list.push(
            Item::new(
                Section::CopyAs,
                "Copy Path",
                Action::CopyText(root.display().to_string()),
            )
            .command("File: Copy Path"),
        );
    }
    list.push(Item::new(
        Section::Modify,
        if pinned {
            "Unpin from Top"
        } else {
            "Pin to Top"
        },
        Action::SetRecentPinned {
            key: key.to_owned(),
            pinned: !pinned,
        },
    ));
    list.push(Item::new(
        Section::Modify,
        "Remove from Recently Opened",
        Action::RemoveRecent(key.to_owned()),
    ));
    if let Some(root) = spec.primary_root() {
        list.push(
            Item::new(
                Section::Window,
                "Reveal in Finder",
                Action::Reveal(root.to_owned()),
            )
            .command("File: Reveal in Finder"),
        );
    }
    list
}

pub(super) fn workspace_root(env: &Env, path: &Path, can_remove: bool) -> Vec<Item> {
    let mut list = vec![
        Item::new(Section::New, "New File…", Action::NewFile(path.to_owned()))
            .command("File: New File…"),
        Item::new(
            Section::New,
            "New Folder…",
            Action::NewFolder(path.to_owned()),
        )
        .command("File: New Folder…"),
        Item::new(
            Section::CopyAs,
            "Copy Path",
            Action::CopyText(path.display().to_string()),
        )
        .command("File: Copy Path"),
        Item::new(
            Section::Modify,
            "Add Folder to Workspace…",
            Action::PromptAddFolderToWorkspace,
        )
        .command("File: Add Folder to Workspace…"),
    ];
    if can_remove {
        list.push(Item::new(
            Section::Modify,
            "Remove Folder from Workspace",
            Action::RemoveFolderFromWorkspace(path.to_owned()),
        ));
    }
    list.push(
        Item::new(
            Section::Modify,
            "Save Workspace As…",
            Action::PromptSaveWorkspaceAs,
        )
        .command("File: Save Workspace As…"),
    );
    list.push(
        Item::new(
            Section::Window,
            "Open in Terminal",
            Action::OpenInTerminal(path.to_owned()),
        )
        .disabled_when(env.restricted, NO_SHELL),
    );
    list.push(
        Item::new(
            Section::Reveal,
            "Reveal in Finder",
            Action::Reveal(path.to_owned()),
        )
        .command("File: Reveal in Finder"),
    );
    list
}
