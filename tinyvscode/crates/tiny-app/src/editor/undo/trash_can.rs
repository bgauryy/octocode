//! The app's own trash folder: moving an item in, listing, restoring and cleaning it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};

use super::{exists, inside};
use crate::editor::fileops;

/// The file in a trash entry that holds the item's original path.
const ORIGIN: &str = ".origin";

/// Moves the trashed item back to `to`, making its folder if that went too. Refused when
/// something is at `to` now.
pub(super) fn restore(trashed: &Path, to: &Path) -> Result<()> {
    if !exists(trashed) {
        bail!("{} is no longer in the trash", trashed.display());
    }
    if exists(to) {
        bail!("{} exists again; it is not overwritten", to.display());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    move_item(trashed, to).with_context(|| format!("could not restore {}", to.display()))?;
    // The entry is empty now but for its note of the origin.
    if let Some(entry) = trashed.parent() {
        let _ = std::fs::remove_file(entry.join(ORIGIN));
        let _ = std::fs::remove_dir(entry);
    }
    Ok(())
}

/// Moves `relative` (a file, folder or link of the open folder) into the trash. Returns its
/// full path and where it went.
pub fn trash(root: &Path, relative: &Path, trash_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let full = fileops::confined(root, relative)?;
    if !exists(&full) {
        bail!("{} no longer exists", relative.display());
    }
    let name = full.file_name().context("the item has no name")?;
    let entry = new_entry(trash_dir)?;
    std::fs::write(entry.join(ORIGIN), full.to_string_lossy().as_bytes())
        .with_context(|| format!("could not write to {}", trash_dir.display()))?;
    let trashed = entry.join(name);
    if let Err(err) = move_item(&full, &trashed) {
        let _ = std::fs::remove_dir_all(&entry);
        return Err(err).with_context(|| format!("could not delete {}", relative.display()));
    }
    Ok((full, trashed))
}

/// A new, empty entry folder in the trash, named so that entries sort oldest first.
fn new_entry(trash_dir: &Path) -> Result<PathBuf> {
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    std::fs::create_dir_all(trash_dir)
        .with_context(|| format!("could not create {}", trash_dir.display()))?;
    for number in 0.. {
        let entry = trash_dir.join(format!("{millis:015}-{}-{number}", std::process::id()));
        match std::fs::create_dir(&entry) {
            Ok(()) => return Ok(entry),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => bail!("could not create {}: {err}", entry.display()),
        }
    }
    unreachable!("the loop over entry numbers has no end")
}

/// Moves a file, folder or link: a rename, or a copy and a removal from another disk.
fn move_item(from: &Path, to: &Path) -> Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
            if let Err(err) = copy_item(from, to) {
                let _ = remove_item(to);
                return Err(err.into());
            }
            remove_item(from).map_err(Into::into)
        }
        Err(err) => Err(err.into()),
    }
}

/// Copies a file, folder or link, links as links, keeping permissions.
fn copy_item(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = from.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(from)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, to);
        #[cfg(windows)]
        return if from.is_dir() {
            std::os::windows::fs::symlink_dir(target, to)
        } else {
            std::os::windows::fs::symlink_file(target, to)
        };
    }
    if meta.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_item(&entry.path(), &to.join(entry.file_name()))?;
        }
        return std::fs::set_permissions(to, meta.permissions());
    }
    std::fs::copy(from, to).map(drop)
}

fn remove_item(path: &Path) -> std::io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// An item in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    /// Where it was.
    pub origin: PathBuf,
    /// Where it is now.
    pub path: PathBuf,
    /// When it was deleted.
    pub when: SystemTime,
}

/// The items in the trash, newest first.
pub fn list_trash(trash_dir: &Path) -> Vec<Trashed> {
    let mut items: Vec<Trashed> = entries(trash_dir)
        .into_iter()
        .filter_map(|entry| {
            let origin = PathBuf::from(std::fs::read_to_string(entry.join(ORIGIN)).ok()?);
            let path = entry.join(origin.file_name()?);
            exists(&path).then(|| Trashed {
                when: entry_time(&entry),
                origin,
                path,
            })
        })
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.when));
    items
}

/// Brings a trashed item back to where it was, which must be inside `root` and free.
pub fn restore_trashed(root: &Path, item: &Trashed) -> Result<PathBuf> {
    let to = inside(root, &item.origin)?;
    restore(&item.path, &to)?;
    Ok(to)
}

/// The entry folders of the trash, oldest first.
fn entries(trash_dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(trash_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries
}

/// When an entry was made, from its name.
fn entry_time(entry: &Path) -> SystemTime {
    let millis = entry
        .file_name()
        .and_then(|name| name.to_str()?.split('-').next()?.parse().ok())
        .unwrap_or(0);
    SystemTime::UNIX_EPOCH + Duration::from_millis(millis)
}

/// The bytes under `path`, links not followed.
fn size_of(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| size_of(&entry.path()))
            .sum(),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    }
}

/// Removes the entries older than `max_age` at `now`, then the oldest until the rest fit in
/// `max_bytes`. Returns how many it removed.
pub fn clean_trash(trash_dir: &Path, now: SystemTime, max_age: Duration, max_bytes: u64) -> usize {
    let mut kept = Vec::new();
    let mut removed = 0;
    for entry in entries(trash_dir) {
        let old = now
            .duration_since(entry_time(&entry))
            .is_ok_and(|age| age > max_age);
        if old {
            removed += usize::from(std::fs::remove_dir_all(&entry).is_ok());
        } else {
            let size = size_of(&entry);
            kept.push((entry, size));
        }
    }
    let mut total: u64 = kept.iter().map(|(_, size)| size).sum();
    for (entry, size) in kept {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_dir_all(&entry).is_ok() {
            removed += 1;
            total -= size;
        }
    }
    removed
}
