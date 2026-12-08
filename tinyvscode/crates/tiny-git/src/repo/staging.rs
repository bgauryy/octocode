//! Diffs of one path, and staging, unstaging and discarding of files, hunks and lines.

use std::ffi::OsStr;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::Repo;
use super::process::with_paths;
use crate::diff::{FileDiff, parse_diff};
use crate::status::{Change, DiffKind};

/// What to do with a hunk or a set of lines of a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchAction {
    /// Add to the index. Valid on an [`DiffKind::Unstaged`] diff.
    Stage,
    /// Remove from the index. Valid on a [`DiffKind::Staged`] diff.
    Unstage,
    /// Revert in the working tree. Valid on an [`DiffKind::Unstaged`] diff.
    Discard,
}

impl Repo {
    /// The diff of one path on one side of the index.
    pub fn diff(&self, change: &Change, kind: DiffKind) -> Result<FileDiff> {
        let mut args: Vec<&OsStr> = [
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "-U3",
        ]
        .iter()
        .map(OsStr::new)
        .collect();
        if self.is_restricted() {
            args.push(OsStr::new("--no-textconv"));
        }
        let untracked = kind == DiffKind::Unstaged && change.is_untracked();
        if untracked {
            // An untracked file has no index entry: compare it with nothing.
            args.extend(["--no-index", "--", "/dev/null"].map(OsStr::new));
        } else {
            if kind == DiffKind::Staged {
                args.push(OsStr::new("--cached"));
            }
            args.push(OsStr::new("--"));
            if kind == DiffKind::Staged
                && let Some(orig) = &change.orig_path
            {
                // Both names, so a staged rename shows as a rename and not as an add.
                args.push(orig.as_os_str());
            }
        }
        args.push(change.path.as_os_str());
        // With `--no-index`, exit code 1 means "differences found".
        let ok_codes: &[i32] = if untracked { &[0, 1] } else { &[0] };
        let out = self.run_allowing(args, ok_codes)?;
        Ok(parse_diff(&String::from_utf8_lossy(&out)))
    }

    /// `git add` for the given paths (also records deletions).
    pub fn stage<P: AsRef<Path>>(&self, paths: &[P]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        self.run(with_paths(
            &["--literal-pathspecs", "add", "-A", "--"],
            paths,
        ))
        .map(drop)
    }

    pub fn stage_all(&self) -> Result<()> {
        self.run(["add", "-A"]).map(drop)
    }

    /// Takes the paths out of the index, leaving the working tree alone.
    pub fn unstage<P: AsRef<Path>>(&self, paths: &[P]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        if self.has_head() {
            self.run(with_paths(
                &["--literal-pathspecs", "reset", "-q", "HEAD", "--"],
                paths,
            ))
            .map(drop)
        } else {
            // Before the first commit there is no HEAD to reset to.
            self.run(with_paths(
                &["--literal-pathspecs", "rm", "-q", "--cached", "-r", "--"],
                paths,
            ))
            .map(drop)
        }
    }

    pub fn unstage_all(&self) -> Result<()> {
        if self.has_head() {
            self.run(["reset", "-q", "HEAD"]).map(drop)
        } else {
            self.run(["rm", "-q", "--cached", "-r", "."]).map(drop)
        }
    }

    /// Throws away working-tree changes: tracked files return to the index version, untracked
    /// files are deleted. Not undoable.
    pub fn discard(&self, changes: &[Change]) -> Result<()> {
        let (untracked, tracked): (Vec<&Change>, Vec<&Change>) =
            changes.iter().partition(|c| c.is_untracked());
        if !tracked.is_empty() {
            let paths: Vec<&Path> = tracked.iter().map(|c| c.path.as_path()).collect();
            self.run(with_paths(
                &["--literal-pathspecs", "checkout", "-q", "--"],
                &paths,
            ))?;
        }
        for change in untracked {
            let full = self.root.join(&change.path);
            std::fs::remove_file(&full)
                .with_context(|| format!("could not delete {}", full.display()))?;
            // Folders that held only this file go too, as git does not track empty folders.
            // `remove_dir` refuses a folder that still has entries, which ends the walk.
            let mut folder = full.parent();
            while let Some(dir) = folder.filter(|dir| *dir != self.root)
                && std::fs::remove_dir(dir).is_ok()
            {
                folder = dir.parent();
            }
        }
        Ok(())
    }

    /// Applies one whole hunk of `diff`.
    pub fn apply_hunk(&self, diff: &FileDiff, hunk: usize, action: PatchAction) -> Result<()> {
        let lines = diff.hunks.get(hunk).context("no such hunk")?.lines.len();
        self.apply_lines(diff, &[(hunk, (0..lines).collect())], action)
    }

    /// Applies only the selected changed lines: per hunk index, the indexes into that hunk's
    /// `lines`. Context lines in the selection are ignored.
    pub fn apply_lines(
        &self,
        diff: &FileDiff,
        selection: &[(usize, Vec<usize>)],
        action: PatchAction,
    ) -> Result<()> {
        if diff.binary {
            bail!("a binary file can only be staged whole");
        }
        let reverse = action != PatchAction::Stage;
        let Some(patch) = diff.patch(selection, reverse)? else {
            bail!("no changed line selected");
        };
        let args: &[&str] = match action {
            PatchAction::Stage => &["apply", "--cached", "--whitespace=nowarn", "-"],
            PatchAction::Unstage => &["apply", "--cached", "-R", "--whitespace=nowarn", "-"],
            PatchAction::Discard => &["apply", "-R", "--whitespace=nowarn", "-"],
        };
        self.run_with_stdin(args, patch.as_bytes())
    }
}
