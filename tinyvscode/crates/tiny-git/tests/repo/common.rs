//! Helpers shared by the round trips: a scratch repository with one commit, and readers of
//! its state through the `git` command line.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;
use tiny_git::{Change, Repo};

/// Twenty numbered lines: edits to line 2 and line 18 are far enough apart to be separate hunks.
pub fn base() -> String {
    (1..=20).fold(String::new(), |mut text, n| {
        writeln!(text, "l{n}").unwrap();
        text
    })
}

/// Line 2 and line 18 replaced, and a line added after line 18.
pub fn edited() -> String {
    base()
        .replace("l2\n", "L2\n")
        .replace("l18\n", "L18\nextra\n")
}

pub fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn repo_with_commit() -> (TempDir, Repo) {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["config", "user.name", "Test"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    fs::write(dir.path().join("f.txt"), base()).unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);
    let repo = Repo::discover_as(dir.path(), false).unwrap();
    (dir, repo)
}

pub fn only_change(repo: &Repo) -> Change {
    let status = repo.status().unwrap();
    assert_eq!(status.changes.len(), 1, "{:?}", status.changes);
    status.changes[0].clone()
}

pub fn index_content(dir: &Path) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["show", ":f.txt"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}
