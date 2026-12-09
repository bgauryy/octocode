//! The entries for Source Control and diffs: a changed file, a group header, a commit and a
//! line of a diff.

use std::path::{Path, PathBuf};

use tiny_core::git::{Change, DiffKind, PatchAction};

use super::tree::{copy_paths, reveal};
use super::{Env, Item, Section};
use crate::app::{Action, Selected};
use crate::scm::diff::DiffAction;
use crate::scm::panel::Group;

/// A row of Staged Changes (`kind` is staged) or of Changes.
pub(super) fn change(root: &Path, change: &Change, kind: DiffKind) -> Vec<Item> {
    let mut list = Vec::new();
    let full = root.join(&change.path);
    let staged = kind == DiffKind::Staged;
    // A deleted file has a diff and nothing to open or show.
    let gone = change.letter(staged) == 'D';
    list.push(Item::new(
        Section::Open,
        "Open Changes",
        Action::Select(Selected {
            change: change.clone(),
            kind,
        }),
    ));
    if !gone {
        list.push(Item::new(
            Section::Open,
            "Open File",
            Action::OpenFile(full.clone()),
        ));
    }
    // A rename is two index entries: both names go together.
    let paths: Vec<PathBuf> = change
        .orig_path
        .iter()
        .cloned()
        .chain([change.path.clone()])
        .collect();
    if staged {
        list.push(Item::new(
            Section::Change,
            "Unstage",
            Action::Unstage(paths),
        ));
    } else {
        list.push(Item::new(Section::Change, "Stage", Action::Stage(paths)));
        list.push(Item::new(
            Section::Change,
            "Discard…",
            Action::ConfirmDiscard(vec![change.clone()]),
        ));
    }
    copy_paths(&mut list, root, &full);
    if !gone {
        list.push(reveal(&full));
    }
    list
}

/// The header of a group of the Source Control list.
pub(super) fn group(env: &Env, group: Group) -> Vec<Item> {
    let mut list = Vec::new();
    match group {
        Group::Staged => list.push(
            Item::new(Section::Change, "Unstage All Changes", Action::UnstageAll)
                .command("Git: Unstage All Changes"),
        ),
        Group::Changes => {
            list.push(
                Item::new(Section::Change, "Stage All Changes", Action::StageAll)
                    .command("Git: Stage All Changes"),
            );
            let unstaged: Vec<Change> = env
                .changes
                .iter()
                .filter(|change| change.is_unstaged())
                .cloned()
                .collect();
            if !unstaged.is_empty() {
                list.push(Item::new(
                    Section::Change,
                    "Discard All Changes…",
                    Action::ConfirmDiscard(unstaged),
                ));
            }
        }
        Group::Commits => {}
    }
    list
}

/// A commit of the history list.
pub(super) fn commit(hash: &str, subject: &str) -> Vec<Item> {
    vec![
        Item::new(
            Section::Open,
            "Show Commit",
            Action::ShowCommit {
                hash: hash.to_owned(),
                subject: subject.to_owned(),
            },
        ),
        Item::new(
            Section::CopyAs,
            "Copy Hash",
            Action::CopyText(hash.to_owned()),
        ),
        Item::new(
            Section::CopyAs,
            "Copy Message",
            Action::CopyText(subject.to_owned()),
        ),
    ]
}

/// One patch entry; discarding throws work away, so it asks first.
fn patch(title: &str, action: DiffAction) -> Item {
    let discards = matches!(
        action,
        DiffAction::Hunk(_, PatchAction::Discard) | DiffAction::Lines(PatchAction::Discard)
    );
    let action = if discards {
        Action::ConfirmPatch(action)
    } else {
        Action::Patch(action)
    };
    Item::new(Section::Change, title, action)
}

/// A line of a diff: open it, copy it, and stage, unstage or discard its hunk or the
/// selected lines.
pub(super) fn diff_line(
    root: &Path,
    path: &Path,
    kind: DiffKind,
    hunk: usize,
    line: Option<u32>,
    text: &str,
    selected: usize,
) -> Vec<Item> {
    let mut list = Vec::new();
    if let Some(line) = line {
        list.push(Item::new(
            Section::Open,
            "Open File",
            Action::OpenFileAt(root.join(path), line),
        ));
    }
    list.push(Item::new(
        Section::CopyAs,
        "Copy Line",
        Action::CopyText(text.to_owned()),
    ));
    let verbs: &[(&str, &str, PatchAction)] = match kind {
        DiffKind::Unstaged => &[
            ("Stage Hunk", "Stage Selected Lines", PatchAction::Stage),
            (
                "Discard Hunk…",
                "Discard Selected Lines…",
                PatchAction::Discard,
            ),
        ],
        DiffKind::Staged => &[(
            "Unstage Hunk",
            "Unstage Selected Lines",
            PatchAction::Unstage,
        )],
    };
    for (of_hunk, _, action) in verbs {
        list.push(patch(of_hunk, DiffAction::Hunk(hunk, *action)));
    }
    if selected > 0 {
        for (_, of_lines, action) in verbs {
            list.push(patch(of_lines, DiffAction::Lines(*action)));
        }
    }
    list
}
