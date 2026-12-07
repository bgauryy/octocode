//! `git status --porcelain=v2 -z --branch` parsing.

use std::path::{Path, PathBuf};

/// Which side of the index a diff shows, and so which actions apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffKind {
    /// Index against `HEAD`: the "Staged Changes" group.
    Staged,
    /// Working tree against the index: the "Changes" group.
    Unstaged,
}

/// The state of the working tree and index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Current branch, or `None` on a detached `HEAD`.
    pub branch: Option<String>,
    /// Abbreviated commit of `HEAD`; `None` before the first commit.
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
}

impl Status {
    /// The "Staged Changes" group.
    pub fn staged(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|c| c.is_staged())
    }

    /// The "Changes" group: modified, deleted, untracked and conflicted paths.
    pub fn unstaged(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|c| c.is_unstaged())
    }

    /// The change of a path in one group.
    pub fn find(&self, path: &Path, kind: DiffKind) -> Option<&Change> {
        self.changes
            .iter()
            .find(|change| change.path == path && change.is_in(kind))
    }
}

/// One changed path. `index` and `worktree` are git's status letters (`M`, `A`, `D`, `R`, `C`,
/// `T`, `U`), `.` for unchanged and `?` for untracked.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Change {
    pub path: PathBuf,
    /// The previous name of a renamed or copied path.
    pub orig_path: Option<PathBuf>,
    pub index: char,
    pub worktree: char,
    pub conflicted: bool,
}

impl Change {
    pub fn is_untracked(&self) -> bool {
        self.worktree == '?'
    }

    pub fn is_staged(&self) -> bool {
        !self.conflicted && self.index != '.' && self.index != '?'
    }

    pub fn is_unstaged(&self) -> bool {
        self.conflicted || self.worktree != '.'
    }

    /// Whether the change is listed in the group a diff of this kind shows.
    pub fn is_in(&self, kind: DiffKind) -> bool {
        match kind {
            DiffKind::Staged => self.is_staged(),
            DiffKind::Unstaged => self.is_unstaged(),
        }
    }

    /// The letter VS Code shows beside the path in the given group: `U` for untracked,
    /// `!` for a conflict, otherwise git's own letter.
    pub fn letter(&self, staged: bool) -> char {
        if self.conflicted {
            '!'
        } else if staged {
            self.index
        } else if self.is_untracked() {
            'U'
        } else {
            self.worktree
        }
    }
}

/// Parses the NUL-separated porcelain v2 output. Unknown records are skipped: the format
/// reserves new record types.
pub fn parse_status(output: &[u8]) -> Status {
    let mut status = Status::default();
    let mut records = output.split(|b| *b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        let record = String::from_utf8_lossy(record);
        let Some((kind, rest)) = record.split_once(' ') else {
            continue;
        };
        match kind {
            "#" => parse_header(rest, &mut status),
            "1" => {
                // 1 XY sub mH mI mW hH hI path
                let mut fields = rest.splitn(8, ' ');
                let xy = fields.next().unwrap_or("..");
                if let Some(path) = fields.nth(6) {
                    status.changes.push(change(xy, path, None, false));
                }
            }
            "2" => {
                // 2 XY sub mH mI mW hH hI Xscore path, then the original path as its own record.
                let mut fields = rest.splitn(9, ' ');
                let xy = fields.next().unwrap_or("..");
                let path = fields.nth(7);
                let orig = records
                    .next()
                    .map(|o| String::from_utf8_lossy(o).into_owned());
                if let Some(path) = path {
                    status.changes.push(change(xy, path, orig, false));
                }
            }
            "u" => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let mut fields = rest.splitn(10, ' ');
                let xy = fields.next().unwrap_or("UU");
                if let Some(path) = fields.nth(8) {
                    status.changes.push(change(xy, path, None, true));
                }
            }
            "?" => status.changes.push(change(".?", rest, None, false)),
            _ => {}
        }
    }
    status
}

fn parse_header(rest: &str, status: &mut Status) {
    let Some((key, value)) = rest.split_once(' ') else {
        return;
    };
    match key {
        "branch.oid" if value != "(initial)" => {
            status.head = Some(value.chars().take(7).collect());
        }
        "branch.head" if value != "(detached)" => status.branch = Some(value.to_owned()),
        "branch.upstream" => status.upstream = Some(value.to_owned()),
        "branch.ab" => {
            for part in value.split(' ') {
                if let Some(n) = part.strip_prefix('+') {
                    status.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    status.behind = n.parse().unwrap_or(0);
                }
            }
        }
        _ => {}
    }
}

fn change(xy: &str, path: &str, orig: Option<String>, conflicted: bool) -> Change {
    let mut letters = xy.chars();
    Change {
        path: PathBuf::from(path),
        orig_path: orig.map(PathBuf::from),
        index: letters.next().unwrap_or('.'),
        worktree: letters.next().unwrap_or('.'),
        conflicted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branch_header_and_every_record_type() {
        let raw = concat!(
            "# branch.oid 1234567890abcdef\0",
            "# branch.head main\0",
            "# branch.upstream origin/main\0",
            "# branch.ab +2 -3\0",
            "1 .M N... 100644 100644 100644 aaa bbb src/with space.rs\0",
            "1 A. N... 000000 100644 100644 aaa bbb added.rs\0",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.rs\0old name.rs\0",
            "u UU N... 100644 100644 100644 100644 a b c conflict.rs\0",
            "? untracked.txt\0",
        );
        let status = parse_status(raw.as_bytes());

        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.head.as_deref(), Some("1234567"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind), (2, 3));

        let paths: Vec<_> = status
            .changes
            .iter()
            .map(|c| c.path.to_str().unwrap())
            .collect();
        assert_eq!(
            paths,
            [
                "src/with space.rs",
                "added.rs",
                "new name.rs",
                "conflict.rs",
                "untracked.txt"
            ]
        );
        assert_eq!(
            status.changes[2].orig_path.as_deref(),
            Some("old name.rs".as_ref())
        );

        let staged: Vec<_> = status.staged().map(|c| c.letter(true)).collect();
        assert_eq!(staged, ['A', 'R']);
        let unstaged: Vec<_> = status.unstaged().map(|c| c.letter(false)).collect();
        assert_eq!(unstaged, ['M', '!', 'U']);
    }

    #[test]
    fn detached_head_and_first_commit_have_no_branch_or_head() {
        let status = parse_status(b"# branch.oid (initial)\0# branch.head (detached)\0");
        assert_eq!(status.branch, None);
        assert_eq!(status.head, None);
    }
}
