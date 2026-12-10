//! Owner-only file creation and atomic replacement. The one place Octocode
//! writes state files: a reader sees the old or the new content, never a mix.
//! On Unix nothing is created through a symlink or readable by other users;
//! other platforms get the atomic replacement and inherit the directory's
//! access control, since no ACLs are set here.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Create `path` (and missing parents) owner-only, `0700`, for private state.
/// An existing directory keeps its mode, because a caller may have pointed at a
/// directory the user chose; it is refused when it is a symlink, when another
/// user owns it, or when every user can write it, since that would let them
/// plant files in it.
pub fn create_private_dir_all(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        // The leaf itself, never through a link: a symlink here could point the
        // caller's private state into another directory.
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "directory path is a symbolic link",
            ));
        }
        // SAFETY: getuid() takes no arguments, has no preconditions, cannot fail,
        // and only reads the caller's real user id.
        let current_uid = unsafe { libc::getuid() };
        if meta.uid() != current_uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "directory is owned by another user",
            ));
        }
        // World-writable lets anyone plant files. Group-writable is accepted:
        // umask 002 systems give each user a private group and create 0775.
        if meta.mode() & 0o002 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "directory is writable by every user",
            ));
        }
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(path)?;
    Ok(())
}

/// Create `path` exclusively, never through a symlink, with at most the
/// owner bits of `mode` (Unix), so no other user can read it from its first
/// byte.
pub fn create_new(path: &Path, mode: u32) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode & 0o700).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = mode;
    options.open(path)
}

/// How far a write is pushed toward the storage device before the call
/// returns. `false` and `true` name [`Durability::Cached`] and
/// [`Durability::Full`], so a caller that only asks "durable or not" passes a
/// `bool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Durability {
    /// Left to the page cache: a crash may lose or reorder the write.
    Cached,
    /// On the device and ordered: what was written before reaches the
    /// device before anything written after, but a power loss may still drop
    /// the newest writes from the device's cache. For state that is rebuilt
    /// when lost and checked when read. Apple: `F_BARRIERFSYNC`, measured at
    /// about 0.6 ms against 4.7 ms for `F_FULLFSYNC` (2026-12-10); where no
    /// barrier exists, `fsync`, which already orders writes.
    Ordered,
    /// On stable storage, surviving a power loss: [`File::sync_all`]
    /// (`F_FULLFSYNC` on Apple).
    Full,
}

impl From<bool> for Durability {
    fn from(durable: bool) -> Self {
        if durable { Self::Full } else { Self::Cached }
    }
}

/// Push `file`'s data and metadata as far as `durability` asks; nothing for
/// [`Durability::Cached`].
pub fn sync_file(file: &File, durability: Durability) -> io::Result<()> {
    match durability {
        Durability::Cached => Ok(()),
        Durability::Full => file.sync_all(),
        Durability::Ordered => barrier(file),
    }
}

/// `F_BARRIERFSYNC`: the file reaches the device and the device orders it
/// before later writes, without flushing the device's whole cache. A file
/// system that refuses the barrier gets the full flush instead.
#[cfg(target_vendor = "apple")]
fn barrier(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: `fcntl` with `F_BARRIERFSYNC` takes no pointer argument and only
    // reads the descriptor, which `file` keeps open for the whole call.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } == 0 {
        return Ok(());
    }
    file.sync_all()
}

#[cfg(not(target_vendor = "apple"))]
fn barrier(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Replace `path` with `bytes` through an owner-only temporary file in the
/// same directory, so readers see the old or the new content, never a mix.
/// A `durability` past [`Durability::Cached`] syncs the file before the
/// rename and the directory after it, as far as it asks.
pub fn write_atomic(
    path: &Path,
    bytes: &[u8],
    durability: impl Into<Durability>,
) -> io::Result<()> {
    write_atomic_mode(path, bytes, 0o600, durability)
}

/// [`write_atomic`] with the owner bits in `mode`, such as `0o700` for an
/// executable installed for the owner only.
pub fn write_atomic_mode(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    durability: impl Into<Durability>,
) -> io::Result<()> {
    write_atomic_with(path, mode, durability, |file| file.write_all(bytes))
}

/// [`write_atomic_mode`] for content streamed by `write` into the temporary
/// file, so a large payload is never held in memory. When `write` fails the
/// temporary is removed and `path` keeps its old content.
pub fn write_atomic_with<T>(
    path: &Path,
    mode: u32,
    durability: impl Into<Durability>,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    let durability = durability.into();
    struct TempGuard<'a> {
        path: Option<&'a Path>,
    }

    impl Drop for TempGuard<'_> {
        fn drop(&mut self) {
            if let Some(path) = self.path {
                let _ = fs::remove_file(path);
            }
        }
    }

    let temporary = unique_sibling(path, "tmp")?;
    let written = {
        // Declared before `file` so on unwind `file` closes before `guard` unlinks.
        let mut guard = TempGuard { path: None };
        let mut file = create_new(&temporary, mode)?;
        guard.path = Some(&temporary);
        let written = write(&mut file)?;
        sync_file(&file, durability)?;
        drop(file);
        fs::rename(&temporary, path)?;
        guard.path = None;
        written
    };
    // The rename already happened; a directory that cannot be synced does not
    // undo it, so this step is best effort.
    if durability != Durability::Cached
        && let Some(parent) = path.parent()
    {
        let _ = sync_dir(parent, durability);
    }
    Ok(written)
}

/// Push the directory `path` as far as `durability` asks, so an entry
/// created, renamed or removed in it survives a crash ([`Durability::Full`])
/// or is ordered before later writes ([`Durability::Ordered`]). The one owner
/// of this durability rule: callers map the error to their own. A no-op for
/// [`Durability::Cached`] and where a directory cannot be opened for syncing
/// (non-Unix).
pub fn sync_dir(path: &Path, durability: Durability) -> io::Result<()> {
    #[cfg(unix)]
    if durability != Durability::Cached {
        sync_file(&File::open(path)?, durability)?;
    }
    #[cfg(not(unix))]
    let _ = (path, durability);
    Ok(())
}

/// A hidden, unpredictable sibling name: `.{name}-{128-bit hex}.{suffix}`.
pub fn unique_sibling(path: &Path, suffix: &str) -> io::Result<PathBuf> {
    let mut nonce = [0_u8; 16];
    getrandom::fill(&mut nonce).map_err(|_| io::Error::other("Cannot create a file name."))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    Ok(path.with_file_name(format!(".{name}-{}.{suffix}", hex::encode(nonce))))
}

#[cfg(test)]
mod tests;
