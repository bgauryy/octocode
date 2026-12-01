//! Canonical directory walk snapshot data types shared between `types` and `search`.

use std::path::{Path, PathBuf};

/// Why the walk's ignore, dot, or default-prune rules left an entry out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Ignored,
    Hidden,
    Pruned,
}

/// One step of a canonical directory walk in depth-first path-component order.
#[derive(Clone, Debug)]
pub enum SnapshotStep {
    /// An entry visited by the walk (including policy-withheld or artifact
    /// directories whose children were not entered, so caller admission
    /// ledgers record them identically to a live walk).
    Entry {
        /// Path relative to [`WalkSnapshot::root`] (`""` for `root` itself).
        rel_path: Box<str>,
        /// Walk depth (`0` for `root`, `1` for direct children, ...).
        depth: u32,
        file_type: Option<std::fs::FileType>,
    },
    /// An entry skipped by ignore, hidden, or default-prune rules.
    LeftOut {
        reason: SkipReason,
        /// Path relative to [`WalkSnapshot::root`] without trailing slash.
        rel_path: Box<str>,
        /// Slash-separated relative path (`dir/` for directories).
        shown: Box<str>,
        depth: u32,
        is_dir: bool,
        file_type: Option<std::fs::FileType>,
    },
    /// An entry or directory the walker could not read.
    Error {
        depth: u32,
        denied: bool,
        message: Box<str>,
    },
}

const _: () = assert!(std::mem::size_of::<SnapshotStep>() <= 56);

impl SnapshotStep {
    /// Walk depth of this step (`0` at the root).
    #[must_use]
    pub fn depth(&self) -> u32 {
        match self {
            Self::Entry { depth, .. } | Self::LeftOut { depth, .. } | Self::Error { depth, .. } => {
                *depth
            }
        }
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::Entry { rel_path, .. } => rel_path.len(),
                Self::LeftOut {
                    rel_path, shown, ..
                } => rel_path.len() + shown.len(),
                Self::Error { message, .. } => message.len(),
            }
    }
}

/// Immutable directory walk snapshot over one canonical root.
#[derive(Debug)]
pub struct WalkSnapshot {
    pub(crate) root: PathBuf,
    pub(crate) steps: Box<[SnapshotStep]>,
    pub(crate) dirs: Box<[PathBuf]>,
    pub(crate) unreadable_ignore_files: Box<[String]>,
}

impl WalkSnapshot {
    /// Canonical root directory of this snapshot.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Ordered steps of the walk.
    #[must_use]
    pub fn steps(&self) -> &[SnapshotStep] {
        &self.steps
    }

    /// Entered directories (the root first), watched by the snapshot's proof.
    #[must_use]
    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// Formatted diagnostics for unreadable ignore files encountered during the walk.
    #[must_use]
    pub fn unreadable_ignore_files(&self) -> &[String] {
        &self.unreadable_ignore_files
    }

    /// Resolve a step's relative path back under [`Self::root`].
    #[must_use]
    pub fn resolve(&self, rel_path: &str) -> PathBuf {
        if rel_path.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel_path)
        }
    }

    /// Approximate heap footprint in bytes for `MEMORY` accounting.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let path_bytes = |p: &Path| std::mem::size_of::<PathBuf>() + p.as_os_str().len();
        std::mem::size_of::<Self>()
            + path_bytes(&self.root)
            + self
                .steps
                .iter()
                .map(SnapshotStep::heap_bytes)
                .sum::<usize>()
            + self.dirs.iter().map(|d| path_bytes(d)).sum::<usize>()
            + self
                .unreadable_ignore_files
                .iter()
                .map(|s| std::mem::size_of::<String>() + s.len())
                .sum::<usize>()
    }
}
