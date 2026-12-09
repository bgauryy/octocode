//! Which entries a menu has, which are disabled, and which ask first.

use std::path::Path;

use tiny_core::git::DiffKind;

use super::{changes, env, selection, targets, titles};
use crate::app::Action;
use crate::scm::panel::Group;
use crate::shell::menu::{Env, Section, TabShows, Target, items};

#[test]
fn restricted_mode_disables_with_a_reason() {
    let changes = changes();
    let open = env(&changes, &[]);
    let restricted = Env {
        restricted: true,
        ..env(&changes, &[])
    };
    for target in [Target::Folder { path: "src".into() }, Target::TreeBlank] {
        let find = |env: &Env| {
            items(&target, env)
                .into_iter()
                .find(|item| item.title == "Open in Terminal")
                .unwrap()
        };
        assert_eq!(find(&open).disabled, None);
        let off = find(&restricted).disabled.unwrap();
        assert!(off.contains("Trust this folder"), "{off}");
        // File operations work in restricted mode, as saving does.
        for item in items(&target, &restricted) {
            if item.section == Section::New {
                assert_eq!(item.disabled, None, "{}", item.title);
            }
        }
    }
}

#[test]
fn entries_that_cannot_apply_are_left_out() {
    let changes = changes();
    let env = env(&changes, &[]);
    let of = |target: Target| of(&env, &target);

    // The folder itself is not renamed or deleted; a file outside it neither.
    let blank = of(Target::TreeBlank);
    assert!(has(&blank, "New File…") && !has(&blank, "Rename…") && !has(&blank, "Delete"));
    let outside = of(Target::File {
        path: "/elsewhere/config.toml".into(),
    });
    assert!(has(&outside, "Open") && has(&outside, "Copy Path"));
    assert!(!has(&outside, "Rename…") && !has(&outside, "Copy Relative Path"));
    // A folder is not duplicated.
    let folder = of(Target::Folder { path: "src".into() });
    assert!(has(&folder, "Rename…") && !has(&folder, "Duplicate"));

    // Changed files open their changes; previews open as text.
    let modified = of(Target::File {
        path: "src/both.rs".into(),
    });
    assert!(has(&modified, "Open Changes") && !has(&modified, "Open as Text"));
    let image = of(Target::File {
        path: "logo.png".into(),
    });
    assert!(has(&image, "Open as Text") && !has(&image, "Open Changes"));

    // The text menu searches for a selection; without one it cannot cut or copy.
    let plain = items(
        &Target::EditorText {
            path: "a.rs".into(),
            line: 3,
            end_line: 3,
            selection: None,
        },
        &env,
    );
    assert!(!titles(&plain).contains(&"Find in Files"));
    let cut = plain.iter().find(|item| item.title == "Cut").unwrap();
    assert!(cut.disabled.is_some());
    let selected = items(
        &Target::EditorText {
            path: "a.rs".into(),
            line: 3,
            end_line: 4,
            selection: Some(selection()),
        },
        &env,
    );
    let find = selected
        .iter()
        .find(|item| item.title == "Find in Files")
        .unwrap();
    assert!(matches!(&find.action, Action::SearchFor(text) if text == "needle here"));
    let with_line = selected
        .iter()
        .find(|item| item.title == "Copy Path with Line")
        .unwrap();
    assert!(matches!(&with_line.action, Action::CopyText(text) if text == "a.rs:3"));

    // The only tab has no others; the last has none to its right.
    let only = of(Target::EditorTab {
        index: 0,
        count: 1,
        path: None,
        shows: TabShows::Other,
    });
    assert_eq!(only, ["Close", "Close All"]);
    let last = of(Target::EditorTab {
        index: 4,
        count: 5,
        path: None,
        shows: TabShows::Other,
    });
    assert!(has(&last, "Close Others") && !has(&last, "Close to the Right"));
}

/// The titles of the menu for `target`, and whether a list of titles has one.
fn of(env: &Env, target: &Target) -> Vec<String> {
    items(target, env)
        .into_iter()
        .map(|item| item.title)
        .collect()
}

fn has(titles: &[String], title: &str) -> bool {
    titles.iter().any(|known| known == title)
}

#[test]
fn change_and_terminal_entries_that_cannot_apply_are_left_out() {
    let changes = changes();
    let env = env(&changes, &[]);
    let of = |target: Target| of(&env, &target);

    // Staged rows unstage; rows of Changes stage or discard; a deleted file has
    // nothing to open.
    for change in &changes {
        let unstaged = of(Target::Change {
            change: change.clone(),
            kind: DiffKind::Unstaged,
        });
        assert!(has(&unstaged, "Stage") && has(&unstaged, "Discard…"));
        assert!(!has(&unstaged, "Unstage"));
        let gone = change.path == Path::new("gone.rs");
        assert_eq!(has(&unstaged, "Open File"), !gone);
    }
    let staged = of(Target::Change {
        change: changes[0].clone(),
        kind: DiffKind::Staged,
    });
    assert!(has(&staged, "Unstage") && !has(&staged, "Discard…"));

    // Line entries need selected lines; discarding asks first.
    let hunk = items(
        &Target::DiffLine {
            path: "a.rs".into(),
            kind: DiffKind::Unstaged,
            hunk: 0,
            line: None,
            text: String::new(),
            selected: 0,
        },
        &env,
    );
    assert_eq!(titles(&hunk), ["Copy Line", "Stage Hunk", "Discard Hunk…"]);
    assert!(matches!(hunk[2].action, Action::ConfirmPatch(_)));
    assert!(matches!(hunk[1].action, Action::Patch(_)));

    // A terminal copies only a selection.
    let quiet = of(Target::Terminal { selection: None });
    assert!(!has(&quiet, "Copy") && has(&quiet, "Paste"));
    // A menu without entries does not open.
    assert!(
        of(Target::ChangeGroup {
            group: Group::Commits
        })
        .is_empty()
    );
}

#[test]
fn a_delete_that_cannot_be_undone_says_it_asks() {
    let changes = changes();
    let target = Target::File {
        path: "a.rs".into(),
    };
    let forever = Env {
        trash: false,
        ..env(&changes, &[])
    };
    assert!(titles(&items(&target, &forever)).contains(&"Delete…"));
    assert!(titles(&items(&target, &env(&changes, &[]))).contains(&"Delete"));
    // Every entry that ends in an ellipsis either asks for a name or asks first.
    for target in targets(&changes) {
        for item in items(&target, &forever) {
            let asks = matches!(
                item.action,
                Action::ConfirmDiscard(_)
                    | Action::ConfirmDelete(_)
                    | Action::ConfirmPatch(_)
                    | Action::NewFile(_)
                    | Action::NewFolder(_)
                    | Action::Rename(_)
                    | Action::PromptAddFolderToWorkspace
                    | Action::PromptSaveWorkspaceAs
            );
            assert_eq!(item.title.ends_with('…'), asks, "{}", item.title);
        }
    }
}
