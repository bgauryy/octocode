//! Writing a file whole, and telling its versions on disk apart.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};

static NEXT_SAVE_SEQ: AtomicU64 = AtomicU64::new(1);

/// What tells a file's versions apart without reading it: its time of change and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    pub fn from_identity((modified, len): (Option<SystemTime>, u64)) -> Self {
        Self { modified, len }
    }
    pub fn identity(self) -> (Option<SystemTime>, u64) {
        (self.modified, self.len)
    }
}

/// The file is not there (a link to nothing counts): not one that cannot be read.
pub fn gone(path: &Path) -> bool {
    matches!(std::fs::metadata(path), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

pub fn stamp(path: &Path) -> Option<Stamp> {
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
    write_file_inner(path, bytes, None)
}

/// Stages an atomic write, checking the source immediately before rename. Guarded writes
/// never fall back to truncating in place; a failed check removes the staged file.
pub fn write_file_checked(path: &Path, bytes: &[u8], check: impl Fn() -> Result<()>) -> Result<()> {
    write_file_inner(path, bytes, Some(&check))
}

fn write_file_inner(
    path: &Path,
    bytes: &[u8],
    check: Option<&dyn Fn() -> Result<()>>,
) -> Result<()> {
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
    // Written over the old content and flushed to the disk before the save counts as done:
    // without the flush a power cut after "saved" could leave the file cut short.
    let in_place = || {
        if check.is_some() {
            bail!("{} cannot be replaced atomically", path.display());
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&target)
            .and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            })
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
    let file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
    {
        Ok(file) => file,
        Err(err) if old.is_some() && can_fallback_temp_open(&err) => return in_place(),
        Err(err) => {
            return Err(err).with_context(|| format!("could not write {}", path.display()));
        }
    };
    if let Some(old) = &old {
        let Ok(temp_meta) = file.metadata() else {
            let _ = std::fs::remove_file(&temp);
            return in_place();
        };
        if !same_owner_and_links(old, &temp_meta) {
            drop(file);
            let _ = std::fs::remove_file(&temp);
            return in_place();
        }
    }
    commit_staged(
        file,
        &temp,
        &target,
        path,
        old.as_ref(),
        bytes,
        |f, b| {
            f.write_all(b)?;
            f.sync_all()
        },
        |from, to| {
            if let Some(check) = check {
                check().map_err(std::io::Error::other)?;
            }
            std::fs::rename(from, to)
        },
    )
}

/// Only directory-level refusal to create a sibling temp file (`0555` directory or special fs
/// while `target` itself already opened writable) may fall back to `in_place()`. Storage/quota/IO
/// errors (`ENOSPC`, `EDQUOT`, `EROFS`, `EIO`, `EMFILE`) must never truncate `target`.
fn can_fallback_temp_open(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "injectable write/rename closures allow deterministic partial-write and rename failure tests"
)]
pub fn commit_staged<W, R>(
    mut file: std::fs::File,
    temp: &Path,
    target: &Path,
    display_path: &Path,
    old: Option<&std::fs::Metadata>,
    bytes: &[u8],
    write_and_sync: W,
    rename_into_place: R,
) -> Result<()>
where
    W: FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
    R: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    let staged = (|| -> std::io::Result<()> {
        if let Some(old) = old {
            file.set_permissions(old.permissions())?;
        }
        write_and_sync(&mut file, bytes)?;
        drop(file);
        rename_into_place(temp, target)?;
        Ok(())
    })();
    if let Err(err) = staged {
        let _ = std::fs::remove_file(temp);
        return Err(err).with_context(|| format!("could not write {}", display_path.display()));
    }
    Ok(())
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
