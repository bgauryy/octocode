//! Writing a file whole, and telling its versions on disk apart.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

static NEXT_SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

/// What tells a file's versions apart without reading it: its time of change and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

/// The file is not there (a link to nothing counts): not one that cannot be read.
pub(super) fn gone(path: &Path) -> bool {
    matches!(std::fs::metadata(path), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

/// Writes `bytes` to the file at `path` without a moment where it is cut short: they go to a
/// new file in the same folder, which then takes the old one's place, with its permissions.
/// A file that is a link is written where the link points. Where replacing would change more
/// than the content (a file with other hard links, owned by someone else), or cannot be done
/// (a folder that refuses new files), the file is written in place. A read-only file is
/// refused.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let old = std::fs::metadata(&target).ok();
    if let Some(old) = &old {
        if old.permissions().readonly() {
            bail!("{} is read-only", path.display());
        }
        // Opening it for writing (without emptying it) asks the system whether we may.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    let in_place = || {
        std::fs::write(&target, bytes)
            .with_context(|| format!("could not write {}", path.display()))
    };
    let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
        return in_place();
    };
    let seq = NEXT_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = folder.join(format!(
        ".{}.{}.{seq}.tinyeditor-save",
        name.to_string_lossy(),
        std::process::id()
    ));
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
    else {
        return in_place();
    };
    let replaced = (|| -> std::io::Result<bool> {
        if let Some(old) = &old {
            if !same_owner_and_links(old, &file.metadata()?) {
                return Ok(false);
            }
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        drop(file);
        std::fs::rename(&temp, &target)?;
        Ok(true)
    })();
    if let Ok(true) = replaced {
        Ok(())
    } else {
        // The new file was not usable; the old one is untouched.
        let _ = std::fs::remove_file(&temp);
        in_place()
    }
}

/// Whether a new file can take the old one's place without changing who owns it or cutting
/// its other names off.
#[cfg(unix)]
fn same_owner_and_links(old: &std::fs::Metadata, new: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    old.nlink() == 1 && old.uid() == new.uid() && old.gid() == new.gid()
}

#[cfg(not(unix))]
fn same_owner_and_links(_old: &std::fs::Metadata, _new: &std::fs::Metadata) -> bool {
    true
}
