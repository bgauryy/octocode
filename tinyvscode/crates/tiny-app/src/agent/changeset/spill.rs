//! GC-immune, `0600`-permissioned content-addressed disk spill for `> 256 KiB` pre-edit snapshots.
//!
//! Spilled snapshots live in a private per-tracker `0700` directory outside `.git/objects`, so they
//! survive `git gc --prune=now`, work identically outside Git repositories, keep resident heap
//! `O(1)` per file, and clean up automatically via RAII [`Drop`].

use std::fmt;
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR_SEQ: AtomicU64 = AtomicU64::new(1);
static NEXT_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_DIR_ATTEMPTS: usize = 16;

/// Private `0700` directory holding spilled snapshots for one [`super::ChangesetTracker`].
pub(super) struct SpillDir {
    path: PathBuf,
}

impl SpillDir {
    /// Creates a fresh private directory for spilled pre-edit snapshots.
    pub(super) fn create() -> Option<Arc<Self>> {
        let pid = std::process::id();
        let home_base = std::env::var_os("TINYEDITOR_HOME")
            .filter(|v| !v.is_empty())
            .map(|h| PathBuf::from(h).join("snapshots"));

        if let Some(base) = &home_base {
            ensure_private_parent(base)?;
        }
        let parent = home_base.unwrap_or_else(std::env::temp_dir);

        for _ in 0..MAX_DIR_ATTEMPTS {
            let seq = NEXT_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!("tinyeditor-snap-{pid}-{seq:x}"));
            let mut builder = DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                builder.mode(0o700);
            }
            if builder.create(&candidate).is_ok() {
                return Some(Arc::new(Self { path: candidate }));
            }
        }
        None
    }
}

impl Drop for SpillDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct SpillFile {
    _dir: Arc<SpillDir>,
    path: PathBuf,
    digest: u64,
    len: usize,
}

impl Drop for SpillFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Ref-counted handle to one spilled snapshot file on disk (`O(1)` heap per entry).
#[derive(Clone)]
pub(crate) struct SpillHandle(Arc<SpillFile>);

impl fmt::Debug for SpillHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpillHandle")
            .field("path", &self.0.path)
            .field("digest", &format_args!("{:016x}", self.0.digest))
            .field("len", &self.0.len)
            .finish()
    }
}

impl PartialEq for SpillHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0.path == other.0.path && self.0.digest == other.0.digest && self.0.len == other.0.len
    }
}

impl Eq for SpillHandle {}

impl SpillHandle {
    /// Writes `bytes` to a fresh `0600` file inside `dir`.
    pub(super) fn write(dir: &Arc<SpillDir>, bytes: &[u8]) -> Option<Self> {
        let digest = fnv1a64(bytes);
        let seq = NEXT_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.path.join(format!("{seq:06x}-{digest:016x}.snap"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path).ok()?;
        if file.write_all(bytes).is_err() || file.flush().is_err() {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(Self(Arc::new(SpillFile {
            _dir: Arc::clone(dir),
            path,
            digest,
            len: bytes.len(),
        })))
    }

    /// Reads the spilled snapshot back from disk as UTF-8 text.
    pub(super) fn read_text(&self) -> Option<String> {
        let bytes = std::fs::read(&self.0.path).ok()?;
        Some(
            String::from_utf8(bytes)
                .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()),
        )
    }

    #[cfg(test)]
    pub(crate) fn path(&self) -> &Path {
        &self.0.path
    }
}

fn ensure_private_parent(dir: &Path) -> Option<()> {
    if dir.is_dir() {
        return Some(());
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir).ok()
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
