use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tiny_agent::window::file_revision;

use super::{KEPT_CHANGED, KEPT_UNSAVED, revert_files};
use crate::agent::changeset::{OriginalFile, SnapshotRef};
use crate::app::App;

/// Takes the window's messages until `done` holds; panics after 10 s.
pub(in crate::agent) fn pump_until(app: &mut App, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(app) {
        assert!(
            Instant::now() < deadline,
            "the changeset work did not finish"
        );
        app.receive();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A tracked file `name` under `root`: its text before the agent (`None`: the agent created
/// it), the text the agent wrote, and the text on disk now.
fn tracked(root: &Path, name: &str, before: Option<&str>, wrote: &str, now: &str) -> OriginalFile {
    std::fs::write(root.join(name), now).unwrap();
    OriginalFile {
        root: root.to_owned(),
        root_rel: PathBuf::from(name),
        full: root.join(name),
        before: before.map(|text| SnapshotRef::Inline(text.to_owned())),
        after: Some(file_revision(wrote.as_bytes())),
    }
}

#[test]
fn revert_restores_only_what_the_agent_wrote_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let files = vec![
        tracked(root, "edited.rs", Some("v1\n"), "agent\n", "agent\n"),
        tracked(root, "changed.rs", Some("v1\n"), "agent\n", "user\n"),
        tracked(root, "created.rs", None, "new\n", "new\n"),
        tracked(root, "open.rs", Some("v1\n"), "agent\n", "agent\n"),
    ];
    let outcome = revert_files(files, &[root.join("open.rs")]);

    assert_eq!(
        std::fs::read_to_string(root.join("edited.rs")).unwrap(),
        "v1\n"
    );
    assert!(!root.join("created.rs").exists());
    // Work the agent did not write stays as it is.
    assert_eq!(
        std::fs::read_to_string(root.join("changed.rs")).unwrap(),
        "user\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("open.rs")).unwrap(),
        "agent\n"
    );

    let restored: Vec<_> = outcome
        .restored
        .iter()
        .map(|(p, removed)| (p.clone(), *removed))
        .collect();
    assert!(restored.contains(&(root.join("edited.rs"), false)));
    assert!(restored.contains(&(root.join("created.rs"), true)));
    let kept: Vec<_> = outcome
        .kept
        .iter()
        .map(|(f, why)| (f.root_rel.clone(), *why))
        .collect();
    assert_eq!(kept.len(), 2);
    assert!(kept.contains(&(PathBuf::from("changed.rs"), KEPT_CHANGED)));
    assert!(kept.contains(&(PathBuf::from("open.rs"), KEPT_UNSAVED)));
}

#[test]
fn a_file_without_a_recorded_write_is_restored_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut file = tracked(root, "old.rs", Some("v1\n"), "agent\n", "anything\n");
    file.after = None;
    let outcome = revert_files(vec![file], &[]);
    assert_eq!(
        std::fs::read_to_string(root.join("old.rs")).unwrap(),
        "v1\n"
    );
    assert!(outcome.kept.is_empty());
}
