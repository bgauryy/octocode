//! Undo of file operations, and the app's own trash that makes a delete undoable.
//!
//! Each file operation (new file, new folder, rename, duplicate, delete) leaves an [`Op`] in
//! the window's journal, newest last. Undo takes the newest back, and only when that cannot
//! lose anything: a made file or copy is removed only while it is still as it was made, a
//! folder only while empty, a rename goes back only to a name that is still free, and a
//! deleted item comes back only to a place that is still free. Otherwise it is refused with
//! the reason, and the operation stays in the journal.
//!
//! A delete moves the item into the trash folder in the home folder (`trash/<entry>/<name>`,
//! with the original path in `trash/<entry>/.origin`), by renaming it there or, from another
//! disk, by copying and then removing it. The trash outlives the window, so "File: Restore
//! Deleted…" can bring an item back after a restart; entries older than [`TRASH_DAYS`] days,
//! and the oldest past [`TRASH_BYTES`] in all, are removed when the app starts.
//!
//! Everything here reads and writes the disk: call it off the UI thread.

#[cfg(test)]
mod tests;
mod trash_can;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

use crate::editor::fileops;
use trash_can::restore;
pub use trash_can::{Trashed, clean_trash, list_trash, restore_trashed, trash};

/// How many operations the journal keeps.
pub const JOURNAL_LEN: usize = 100;
/// Deleted items are kept this many days.
pub const TRASH_DAYS: u64 = 7;
/// The most the trash holds, in bytes; the oldest entries go first.
pub const TRASH_BYTES: u64 = 1 << 30;

/// What tells a file's versions apart without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Self> {
        let meta = path.symlink_metadata().ok()?;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// A file operation that was done, with what undoing it needs. Paths are full paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// A new, empty file, as it was right after it was made.
    Created {
        path: PathBuf,
        stamp: Option<Stamp>,
    },
    CreatedFolder(PathBuf),
    Renamed {
        from: PathBuf,
        to: PathBuf,
    },
    /// A copy, as it was right after it was made.
    Duplicated {
        copy: PathBuf,
        stamp: Option<Stamp>,
    },
    /// An item moved into the trash: `trashed` is where it is now.
    Deleted {
        from: PathBuf,
        trashed: PathBuf,
    },
}

impl Op {
    /// What undoing it does, for the palette and notices: "remove the new file a.txt".
    pub fn undo_title(&self) -> String {
        let name = |path: &Path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        match self {
            Self::Created { path, .. } => format!("remove the new file {}", name(path)),
            Self::CreatedFolder(path) => format!("remove the new folder {}", name(path)),
            Self::Renamed { from, to } => format!("rename {} back to {}", name(to), name(from)),
            Self::Duplicated { copy, .. } => format!("remove the copy {}", name(copy)),
            Self::Deleted { from, .. } => format!("restore {}", name(from)),
        }
    }
}

/// What an undo did, for the window to follow (tabs, tree, notice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undone {
    Removed(PathBuf),
    /// The item at `from` is back at `to`.
    Renamed {
        from: PathBuf,
        to: PathBuf,
    },
    Restored(PathBuf),
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `full`, checked to be inside `root` the way file operations check their paths.
fn inside(root: &Path, full: &Path) -> Result<PathBuf> {
    let relative = fileops::relative_to(root, full)
        .with_context(|| format!("{} is not inside the open folder", full.display()))?;
    fileops::confined(root, relative)
}

/// Takes `op` back, or says why it cannot without losing something.
pub fn undo(root: &Path, op: &Op) -> Result<Undone> {
    let shown = |path: &Path| {
        fileops::relative_to(root, path)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    match op {
        Op::Created { path, stamp } | Op::Duplicated { copy: path, stamp } => {
            let path = inside(root, path)?;
            if !exists(&path) {
                bail!("{} is already gone", shown(&path));
            }
            if Stamp::of(&path) != *stamp {
                bail!("{} changed since it was made; it stays", shown(&path));
            }
            std::fs::remove_file(&path)
                .with_context(|| format!("could not remove {}", shown(&path)))?;
            Ok(Undone::Removed(path))
        }
        Op::CreatedFolder(path) => {
            let path = inside(root, path)?;
            let empty = std::fs::read_dir(&path)
                .with_context(|| format!("{} is already gone", shown(&path)))?
                .next()
                .is_none();
            if !empty {
                bail!("{} is not empty any more; it stays", shown(&path));
            }
            std::fs::remove_dir(&path)
                .with_context(|| format!("could not remove {}", shown(&path)))?;
            Ok(Undone::Removed(path))
        }
        Op::Renamed { from, to } => {
            let (from, to) = (inside(root, from)?, inside(root, to)?);
            if !exists(&to) {
                bail!("{} is gone", shown(&to));
            }
            // A rename that changed only case: the old name finds the same file.
            if exists(&from) && !fileops::same_file(&from, &to) {
                bail!("{} exists again; it is not overwritten", shown(&from));
            }
            std::fs::rename(&to, &from)
                .with_context(|| format!("could not rename {}", shown(&to)))?;
            Ok(Undone::Renamed { from: to, to: from })
        }
        Op::Deleted { from, trashed } => {
            let from = inside(root, from)?;
            restore(trashed, &from)?;
            Ok(Undone::Restored(from))
        }
    }
}
