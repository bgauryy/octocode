//! Who last changed one line (`git blame --porcelain -L n,n`).

use std::path::Path;

use anyhow::Result;

use super::Repo;

/// The commit that last changed a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineBlame {
    pub hash: String,
    pub author: String,
    /// Seconds since the Unix epoch.
    pub author_time: i64,
    pub summary: String,
    /// The line is changed in the working tree and not committed yet.
    pub uncommitted: bool,
}

impl Repo {
    /// Who last changed line `line` (1-based) of `path` as it is on disk; `None` in a repository
    /// with no commits, for an untracked file, or a line past the end.
    pub fn blame_line(&self, path: &Path, line: u32) -> Result<Option<LineBlame>> {
        if !self.has_head() || line == 0 {
            return Ok(None);
        }
        // Git takes a path inside the work tree either way.
        let rel = path.strip_prefix(self.root()).unwrap_or(path);
        let out = self.run_allowing(
            [
                "--literal-pathspecs".to_owned(),
                "blame".to_owned(),
                "--porcelain".to_owned(),
                "-L".to_owned(),
                format!("{line},{line}"),
                "--".to_owned(),
                rel.to_string_lossy().into_owned(),
            ],
            // 128: an untracked file or a line past the end.
            &[0, 128],
        )?;
        Ok(parse_porcelain(&String::from_utf8_lossy(&out)))
    }
}

/// The first entry of `git blame --porcelain` output.
fn parse_porcelain(out: &str) -> Option<LineBlame> {
    let mut lines = out.lines();
    let hash = lines.next()?.split(' ').next()?.to_owned();
    let mut blame = LineBlame {
        uncommitted: hash.bytes().all(|b| b == b'0'),
        hash,
        author: String::new(),
        author_time: 0,
        summary: String::new(),
    };
    for line in lines {
        if line.starts_with('\t') {
            break;
        }
        if let Some(author) = line.strip_prefix("author ") {
            author.clone_into(&mut blame.author);
        } else if let Some(time) = line.strip_prefix("author-time ") {
            blame.author_time = time.trim().parse().unwrap_or(0);
        } else if let Some(summary) = line.strip_prefix("summary ") {
            summary.clone_into(&mut blame.summary);
        }
    }
    Some(blame)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;
    use crate::repo::process::{LOCAL_GIT_TIMEOUT, run_command_bounded};

    fn git(dir: &Path, args: &[&str]) {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(dir).args(args);
        let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn a_committed_line_names_its_author_and_an_edited_one_is_uncommitted() {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-git-tests");
        std::fs::create_dir_all(&base).expect("tmp base");
        let base = base.canonicalize().expect("canonical base");
        let dir = tempfile::TempDir::new_in(base).expect("tempdir");
        let root = dir.path();
        git(root, &["init", "-q"]);
        std::fs::write(root.join("a.txt"), "one\ntwo\n").expect("write");
        git(root, &["add", "a.txt"]);
        git(
            root,
            &[
                "-c",
                "user.name=Ada",
                "-c",
                "user.email=ada@example.com",
                "commit",
                "-qm",
                "first lines",
            ],
        );
        let repo = Repo::discover_as(root, false).expect("repo");
        let blame = repo
            .blame_line(&root.join("a.txt"), 2)
            .expect("blame")
            .expect("line 2");
        assert_eq!(blame.author, "Ada");
        assert_eq!(blame.summary, "first lines");
        assert!(!blame.uncommitted && blame.author_time > 0);

        std::fs::write(root.join("a.txt"), "one\nTWO\n").expect("edit");
        let edited = repo
            .blame_line(&root.join("a.txt"), 2)
            .expect("blame")
            .expect("line 2");
        assert!(edited.uncommitted);
        assert_eq!(
            repo.blame_line(&root.join("a.txt"), 9)
                .expect("past the end"),
            None
        );
    }
}
