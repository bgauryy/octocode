//! Branches, the history list, `git show` and the stash.

use std::fs;
use std::path::Path;

use tempfile::TempDir;
use tiny_git::Repo;

use crate::common::{edited, git, repo_with_commit};

#[test]
fn branches_and_unstage_before_first_commit() {
    let (_dir, repo) = repo_with_commit();
    repo.create_branch("feature/x").unwrap();
    assert_eq!(repo.status().unwrap().branch.as_deref(), Some("feature/x"));
    repo.checkout("main").unwrap();
    let mut branches = repo.branches().unwrap();
    branches.sort();
    assert_eq!(branches, ["feature/x", "main"]);

    let fresh = TempDir::new().unwrap();
    git(fresh.path(), &["init", "-q", "-b", "main"]);
    fs::write(fresh.path().join("a.txt"), "a\n").unwrap();
    let repo = Repo::discover_as(fresh.path(), false).unwrap();
    repo.stage_all().unwrap();
    assert_eq!(repo.status().unwrap().staged().count(), 1);
    repo.unstage(&["a.txt"]).unwrap();
    assert_eq!(repo.status().unwrap().staged().count(), 0);
    assert!(repo.log(5).unwrap().is_empty());
    assert_eq!(repo.files().unwrap(), [Path::new("a.txt")]);
}

#[test]
fn show_gives_the_diff_of_one_commit() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    fs::write(dir.path().join("other.txt"), "new\n").unwrap();
    repo.stage_all().unwrap();
    repo.commit("second", false).unwrap();

    let log = repo.log(5).unwrap();
    let shown = repo.show(&log[0].hash).unwrap();
    assert!(
        shown.starts_with("diff --git "),
        "no commit message: {shown}"
    );
    assert_eq!(shown.matches("diff --git ").count(), 2);
    assert!(shown.contains("-l2\n+L2\n"));
    assert!(shown.contains("+new\n"));
    // The first commit has no parent: everything in it is an addition.
    let first = repo.show(&log[1].hash).unwrap();
    assert!(first.contains("+l1\n") && !first.contains("\n-l"));
    assert!(
        repo.show("--output=/tmp/x").is_err(),
        "an option is not a commit"
    );
}

#[test]
fn stash_and_pop_round_trip() {
    let (dir, repo) = repo_with_commit();
    assert!(repo.stashes().unwrap().is_empty());
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    fs::write(dir.path().join("untracked.txt"), "u\n").unwrap();

    repo.stash("work in progress").unwrap();
    assert!(repo.status().unwrap().changes.is_empty());
    assert!(!dir.path().join("untracked.txt").exists());
    let stashes = repo.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    assert!(stashes[0].contains("work in progress"), "{stashes:?}");

    repo.pop_stash(0).unwrap();
    assert_eq!(repo.status().unwrap().changes.len(), 2);
    assert_eq!(
        fs::read_to_string(dir.path().join("f.txt")).unwrap(),
        edited()
    );
    assert!(repo.stashes().unwrap().is_empty());

    // Nothing to stash, and no such stash: git's message is the error.
    repo.stash("").unwrap();
    assert!(repo.status().unwrap().changes.is_empty());
    repo.pop_stash(0).unwrap();
    assert!(repo.pop_stash(3).is_err());

    repo.set_restricted(true);
    let err = repo.stash("x").unwrap_err().to_string();
    assert!(err.contains("restricted"), "{err}");
    assert!(repo.pop_stash(0).is_err());
}

#[test]
fn graph_lanes_and_per_file_timeline_history() {
    let (dir, repo) = repo_with_commit();
    repo.create_branch("topic").unwrap();
    fs::write(dir.path().join("topic.txt"), "branch edit\n").unwrap();
    repo.stage_all().unwrap();
    repo.commit("topic commit", false).unwrap();

    repo.checkout("main").unwrap();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    repo.stage_all().unwrap();
    repo.commit("main edit f", false).unwrap();

    git(
        dir.path(),
        &["merge", "--no-ff", "-q", "-m", "merge topic", "topic"],
    );

    let log = repo.log(10).unwrap();
    assert_eq!(log.len(), 4);
    assert!(log[0].graph.contains('●'), "merge graph: {:?}", log[0]);
    assert!(
        log.iter()
            .any(|c| c.graph.contains('│') || !c.graph_connector.is_empty()),
        "merge history should carry branch lane glyphs: {log:?}"
    );

    let f_history = repo.file_log(&dir.path().join("f.txt"), 10).unwrap();
    assert_eq!(f_history.len(), 2);
    assert_eq!(f_history[0].subject, "main edit f");

    let diff = repo
        .show_file_diff(&f_history[0].hash, &dir.path().join("f.txt"))
        .unwrap();
    assert!(diff.contains("-l2\n+L2\n"), "{diff}");
}
