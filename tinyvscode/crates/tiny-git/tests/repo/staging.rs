//! Staging, unstaging and discarding files, hunks and single lines.

use std::fmt::Write as _;
use std::fs;

use tiny_git::{Change, DiffKind, LineKind, PatchAction};

use crate::common::{base, edited, git, index_content, only_change, repo_with_commit};

#[test]
fn file_stage_unstage_discard_and_commit() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    fs::write(dir.path().join("new file.txt"), "hello\n").unwrap();

    let status = repo.status().unwrap();
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!(status.staged().count(), 0);
    assert_eq!(status.unstaged().count(), 2);

    repo.stage(&["f.txt", "new file.txt"]).unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.staged().count(), 2);
    assert_eq!(status.unstaged().count(), 0);

    repo.unstage(&["new file.txt"]).unwrap();
    let status = repo.status().unwrap();
    assert_eq!(status.staged().count(), 1);
    let untracked: Vec<Change> = status.unstaged().cloned().collect();
    assert!(untracked[0].is_untracked());

    repo.discard(&untracked).unwrap();
    assert!(!dir.path().join("new file.txt").exists());

    repo.commit("second\n\nbody", false).unwrap();
    assert!(repo.status().unwrap().changes.is_empty());
    assert_eq!(repo.last_commit_message().unwrap(), "second\n\nbody");
    let log = repo.log(10).unwrap();
    assert_eq!(
        log.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(),
        ["second", "base"]
    );

    repo.commit("second, amended", true).unwrap();
    assert_eq!(repo.log(10).unwrap().len(), 2);
    assert_eq!(repo.last_commit_message().unwrap(), "second, amended");
}

#[test]
fn stage_and_unstage_one_hunk() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    let change = only_change(&repo);

    let diff = repo.diff(&change, DiffKind::Unstaged).unwrap();
    assert_eq!(diff.hunks.len(), 2);

    repo.apply_hunk(&diff, 0, PatchAction::Stage).unwrap();
    assert_eq!(index_content(dir.path()), base().replace("l2\n", "L2\n"));
    let change = only_change(&repo);
    assert_eq!(
        repo.diff(&change, DiffKind::Unstaged).unwrap().hunks.len(),
        1
    );

    let staged = repo.diff(&change, DiffKind::Staged).unwrap();
    assert_eq!(staged.hunks.len(), 1);
    repo.apply_hunk(&staged, 0, PatchAction::Unstage).unwrap();
    assert_eq!(index_content(dir.path()), base());
    assert_eq!(
        fs::read_to_string(dir.path().join("f.txt")).unwrap(),
        edited()
    );
}

#[test]
fn stage_unstage_and_discard_single_lines() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    let change = only_change(&repo);
    let diff = repo.diff(&change, DiffKind::Unstaged).unwrap();

    // Second hunk: "-l18", "+L18", "+extra". Stage only the "extra" line.
    let hunk = &diff.hunks[1];
    let extra = hunk.lines.iter().position(|l| l.text == "extra").unwrap();
    assert_eq!(hunk.lines[extra].kind, LineKind::Added);
    repo.apply_lines(&diff, &[(1, vec![extra])], PatchAction::Stage)
        .unwrap();
    assert_eq!(
        index_content(dir.path()),
        base().replace("l18\n", "l18\nextra\n")
    );

    // Unstage that line again from the staged diff.
    let change = only_change(&repo);
    let staged = repo.diff(&change, DiffKind::Staged).unwrap();
    let line = staged.hunks[0]
        .lines
        .iter()
        .position(|l| l.text == "extra")
        .unwrap();
    repo.apply_lines(&staged, &[(0, vec![line])], PatchAction::Unstage)
        .unwrap();
    assert_eq!(index_content(dir.path()), base());

    // Discard only the l18 -> L18 replacement in the working tree; "extra" and L2 stay.
    let diff = repo.diff(&only_change(&repo), DiffKind::Unstaged).unwrap();
    let hunk = &diff.hunks[1];
    let replaced: Vec<usize> = hunk
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.text.eq_ignore_ascii_case("l18"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(replaced.len(), 2);
    repo.apply_lines(&diff, &[(1, replaced)], PatchAction::Discard)
        .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("f.txt")).unwrap(),
        edited().replace("L18", "l18")
    );
}

#[test]
fn untracked_file_diff_and_staged_rename() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("added.txt"), "a\nb\n").unwrap();
    let change = only_change(&repo);
    let diff = repo.diff(&change, DiffKind::Unstaged).unwrap();
    assert_eq!(diff.hunks.len(), 1);
    assert!(
        diff.hunks[0]
            .lines
            .iter()
            .all(|l| l.kind == LineKind::Added)
    );
    repo.discard(&[change]).unwrap();

    git(dir.path(), &["mv", "f.txt", "renamed.txt"]);
    let change = only_change(&repo);
    assert_eq!(change.letter(true), 'R');
    assert_eq!(change.orig_path.as_deref(), Some("f.txt".as_ref()));
    let diff = repo.diff(&change, DiffKind::Staged).unwrap();
    assert!(diff.header.contains("rename from f.txt"), "{}", diff.header);
}

#[test]
fn stage_lines_from_two_hunks_in_one_patch() {
    let (dir, repo) = repo_with_commit();
    fs::write(dir.path().join("f.txt"), edited()).unwrap();
    let diff = repo.diff(&only_change(&repo), DiffKind::Unstaged).unwrap();
    let pick = |hunk: usize, text: &str| {
        let line = diff.hunks[hunk]
            .lines
            .iter()
            .position(|l| l.text == text)
            .unwrap();
        (hunk, vec![line])
    };
    // The added "L2" of the first hunk (without removing "l2") and "extra" of the second.
    repo.apply_lines(
        &diff,
        &[pick(1, "extra"), pick(0, "L2")],
        PatchAction::Stage,
    )
    .unwrap();
    assert_eq!(
        index_content(dir.path()),
        base()
            .replace("l2\n", "l2\nL2\n")
            .replace("l18\n", "l18\nextra\n")
    );
}

#[test]
fn stage_hunk_larger_than_os_pipe_buffer() {
    let (dir, repo) = repo_with_commit();
    let big = (0..8_000).fold(String::new(), |mut text, i| {
        writeln!(text, "line-{i:05}-padding-for-pipe-buffer").unwrap();
        text
    });
    assert!(big.len() > 256 * 1024);
    fs::write(dir.path().join("f.txt"), &big).unwrap();
    let diff = repo.diff(&only_change(&repo), DiffKind::Unstaged).unwrap();
    repo.apply_hunk(&diff, 0, PatchAction::Stage).unwrap();
    assert_eq!(index_content(dir.path()), big);
}
