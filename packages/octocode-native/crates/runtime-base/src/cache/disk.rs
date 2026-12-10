use super::{CacheClass, CacheConfig, CacheKey, DiskCodec};
use octocode_engine::stamp::SourceStamp;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

mod capacity;
mod read;
#[cfg(any(test, feature = "test-support"))]
pub use capacity::RESERVATIONS;
pub(super) use capacity::{CANCEL_SLICE, REUSE_LOCK_WAIT, StagedFile, Wait};
#[cfg(test)]
pub(super) use capacity::{RESCANS, SCANS};

#[cfg(test)]
thread_local! {
    /// Entry header opens [`expired`] ran on this thread.
    pub(in crate::cache) static HEADER_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Full entry file reads [`Disk::read`] ran on this thread (the saved-answer
    /// tests of `octocode-providers` count them too).
    pub static ENTRY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The extension of an entry file: a header line followed by the codec's value bytes.
pub(super) const ENTRY_EXTENSION: &str = "entry";
/// The extension of a hard link another store's entry is shared through
/// ([`Disk::link`]): its header is that store's, so its age is this store's.
pub(super) const LINK_EXTENSION: &str = "link";

/// Why a write was not kept.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotStored {
    /// The entry is over the store's byte budget, or its class is already
    /// expired: nothing was attempted.
    Refused,
    /// The store's lock was not taken: busy to the deadline (`None`), or the
    /// filesystem refused with this kind.
    Unlocked(Option<std::io::ErrorKind>),
    /// The request was cancelled.
    Cancelled,
    /// The filesystem failed the write with this kind (a full disk, a quota,
    /// a read-only directory).
    Failed(std::io::ErrorKind),
}

/// Whether `kind` is the filesystem refusing access, not contention: the
/// store cannot be written until the home is changed.
pub(super) fn refused_for_access(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    )
}

/// The name before an entry's stem in the name of its lock file ([`Disk::entry_lock`]).
pub(super) const ENTRY_LOCK_PREFIX: &str = "assessment-";

/// The first line of an entry file: how the entry ages. The codec's value
/// bytes follow the newline as they are, so a body is never re-encoded.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiskHeader {
    pub(super) class: CacheClass,
    pub(super) stored_at_unix: u64,
}

impl DiskHeader {
    /// How old the entry in `file` is at `now` (unix seconds): since it was
    /// stored, or for an idle class since its last use, which every read
    /// records as the file's modification time. A date ahead of the clock
    /// is skew while it stays within the class's own lifetime; past it the
    /// date cannot be true, so the entry is as old as that lifetime and
    /// expires like any other ([`Self::skewed`]).
    pub(super) fn age(&self, file: &fs::File, now: u64) -> Duration {
        let used = self
            .class
            .idle()
            .and_then(|_| file.metadata().and_then(|meta| meta.modified()).ok());
        self.age_at(used, now)
    }

    /// [`Self::age`] with the entry file's modification time already read
    /// (`used`; only an idle class reads it).
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Converts stored unix-second header timestamps into entry age Duration"
        )
    )]
    pub(super) fn age_at(&self, used: Option<SystemTime>, now: u64) -> Duration {
        if self.class.idle().is_some()
            && let Some(used) = used
        {
            return match SystemTime::now().duration_since(used) {
                Ok(age) => age,
                Err(ahead) => self.skewed(ahead.duration()),
            };
        }
        if self.stored_at_unix > now {
            return self.skewed(Duration::from_secs(self.stored_at_unix - now));
        }
        Duration::from_secs(now - self.stored_at_unix)
    }

    /// The age of an entry dated `ahead` of the clock: new while within its
    /// class's lifetime, expired past it. An entry that never expires has no
    /// lifetime to outrun.
    fn skewed(&self, ahead: Duration) -> Duration {
        match self.class.ttl() {
            Some(ttl) if ahead > ttl => ttl,
            _ => Duration::ZERO,
        }
    }

    /// The header line and the value bytes of an entry file.
    pub(super) fn split(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let end = bytes.iter().position(|byte| *byte == b'\n')?;
        let header = serde_json::from_slice(&bytes[..end]).ok()?;
        Some((header, &bytes[end + 1..]))
    }
}

/// Age past which a `.tmp` file in the store is a crash leftover; a live
/// write holds its temp file for milliseconds.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Crash-leftover age threshold for orphaned .tmp files during cache pruning"
    )
)]
const ORPHAN_TEMP_AGE: Duration = Duration::from_secs(10 * 60);

/// Whether a failed read means the entry itself is unusable (a symlink, a
/// non-regular file, or past the entry bound), not that reading it failed for
/// an environmental reason such as permissions or open-file limits.
fn entry_is_invalid(error: &std::io::Error) -> bool {
    if error.kind() == std::io::ErrorKind::InvalidInput {
        return true;
    }
    // `O_NOFOLLOW` reports a symlink swapped in after the type check as ELOOP.
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ELOOP) {
        return true;
    }
    false
}

/// An idle entry's use is recorded once it has aged this fraction of its
/// lifetime: a read can shorten what it keeps by at most this share.
pub(super) const TOUCH_FRACTION: u32 = 64;

/// How much of an entry file [`expired`] reads: its header line.
const HEADER_BYTES: usize = 512;

/// Whether the entry file at `path` is past its class's lifetime, read from
/// its header line alone, never its value. A file whose header does not
/// parse is not judged here (its read evicts it).
fn expired(path: &std::path::Path, now: u64) -> bool {
    #[cfg(test)]
    HEADER_OPENS.with(|opens| opens.set(opens.get() + 1));
    let Ok(file) = crate::private_file::open_no_follow(path, false) else {
        return false;
    };
    let mut head = Vec::with_capacity(HEADER_BYTES);
    if std::io::Read::read_to_end(
        &mut std::io::Read::take(&file, HEADER_BYTES as u64),
        &mut head,
    )
    .is_err()
    {
        return false;
    }
    DiskHeader::split(&head).is_some_and(|(header, _)| {
        let age = header.age(&file, now);
        !header.class.is_live(age)
    })
}

/// The wall clock as the header's unsigned unix seconds.
pub(super) fn now_unix() -> u64 {
    crate::civil_date::unix_secs().unsigned_abs()
}

/// Set `file`'s modification time to now. A read-only handle may not set
/// times (Windows), so a writer is the fallback.
fn touch_file(file: &fs::File, path: &std::path::Path) {
    let now = SystemTime::now();
    if file.set_modified(now).is_err()
        && let Ok(writer) = fs::File::options().write(true).open(path)
    {
        let _ = writer.set_modified(now);
    }
}

pub struct Disk {
    dir: PathBuf,
    min_ttl: Option<Duration>,
    /// Entry files this store published or tried to ([`Disk::publish`]):
    /// tests count the writes a call makes through one store.
    #[cfg(any(test, feature = "test-support"))]
    writes: std::sync::atomic::AtomicUsize,
}

/// Outcome of [`Disk::touch`].
#[derive(Clone, Copy, Debug)]
pub(super) enum TouchResult {
    Missing,
    Live(Option<SourceStamp>),
}

impl Disk {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_min_ttl(dir, None)
    }

    pub fn with_min_ttl(dir: PathBuf, min_ttl: Option<Duration>) -> Self {
        Self {
            dir,
            min_ttl,
            #[cfg(any(test, feature = "test-support"))]
            writes: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Entry files this store published or tried to publish.
    #[cfg(any(test, feature = "test-support"))]
    pub fn writes(&self) -> usize {
        self.writes.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn set_min_ttl(&mut self, min_ttl: Option<Duration>) {
        self.min_ttl = min_ttl;
    }

    pub fn file(&self, key: &CacheKey) -> PathBuf {
        let mut digest = octocode_engine::digest::HashWriter::default();
        // Domain separation for cache entry filenames.
        digest.update(b"octocode-cache-store");
        for value in [&key.namespace, &key.scope, &key.resource] {
            digest.update((value.len() as u64).to_le_bytes());
            digest.update(value.as_bytes());
        }
        self.dir.join(format!(
            "{}.{ENTRY_EXTENSION}",
            hex::encode(digest.finalize())
        ))
    }

    /// The lock file of `key`'s entry, for a store whose writers take one per
    /// entry. It is named by the entry's own stem, so a scan can tell it has
    /// outlived the entry ([`super::disk::capacity`]).
    pub(crate) fn entry_lock(&self, key: &CacheKey) -> PathBuf {
        let entry = self.file(key);
        let stem = entry
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.dir.join(format!("{ENTRY_LOCK_PREFIX}{stem}.lock"))
    }

    /// Whether `key`'s entry exists and is live; if so it counts as used now
    /// and returns its post-touch [`SourceStamp`].
    pub(super) fn touch(&self, key: &CacheKey) -> TouchResult {
        let path = self.file(key);
        // A use of an expired entry restarts nothing: its lifetime is over,
        // and a touch would serve it again until a scan removes it.
        if expired(&path, now_unix()) {
            return TouchResult::Missing;
        }
        let Ok(file) = crate::private_file::open_no_follow(&path, false) else {
            return TouchResult::Missing;
        };
        touch_file(&file, &path);
        let stamp = fs::symlink_metadata(&path)
            .ok()
            .and_then(|meta| SourceStamp::of(&meta));
        TouchResult::Live(stamp)
    }

    /// Update an already stamp-validated idle entry's `mtime` and return its
    /// refreshed [`SourceStamp`].
    pub(super) fn touch_idle_file(path: &std::path::Path) -> Option<SourceStamp> {
        let file = crate::private_file::open_no_follow(path, false).ok()?;
        touch_file(&file, path);
        fs::symlink_metadata(path)
            .ok()
            .and_then(|meta| SourceStamp::of(&meta))
    }

    /// Give this directory its own hard link to the entry `source` holds under
    /// `key`. The file then lives while either directory keeps its link: each
    /// expires and evicts its own, as it would a copy, and the other's reader
    /// is unaffected; a replaced entry is a new file, so a link keeps what it
    /// linked. False (another filesystem, no link support) means no link.
    pub fn link(&self, source: &Self, key: &CacheKey, config: &CacheConfig) -> bool {
        self.publish_link(&source.file(key), &self.link_file(key), config)
    }

    /// The value bytes of this directory's link for `key`. Every read restarts
    /// the link's lifetime, so a link outlives what its reader read it for.
    pub fn read_link(&self, key: &CacheKey, config: &CacheConfig) -> Option<Vec<u8>> {
        let path = self.link_file(key);
        let read = crate::private_file::open_no_follow(&path, false).and_then(|file| {
            let bytes = crate::private_file::read_limited(&file, config.disk_bytes)?;
            Ok((file, bytes))
        });
        let (file, bytes) = match read {
            Ok(read) => read,
            Err(error) => {
                if entry_is_invalid(&error) {
                    let _ = fs::remove_file(&path);
                }
                return None;
            }
        };
        touch_file(&file, &path);
        // The value in place: the header goes, with no second buffer.
        let header = bytes.len() - DiskHeader::split(&bytes)?.1.len();
        let mut value = bytes;
        value.drain(..header);
        Some(value)
    }

    /// Whether this directory still links `key`, counting as a use of the
    /// link as [`Self::read_link`] does, without reading it: a link used less
    /// than its lifetime over [`TOUCH_FRACTION`] ago keeps that use.
    pub fn refresh_link(&self, key: &CacheKey) -> bool {
        let path = self.link_file(key);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|used| SystemTime::now().duration_since(used).ok());
        let lifetime = crate::cache::CONTINUATION_IDLE;
        if age.is_some_and(|age| age < lifetime / TOUCH_FRACTION) {
            return true;
        }
        // A link past its lifetime is gone to the next scan: no use restarts it.
        if age.is_some_and(|age| age >= lifetime) {
            return false;
        }
        crate::private_file::open_no_follow(&path, false)
            .map(|file| touch_file(&file, &path))
            .is_ok()
    }

    fn link_file(&self, key: &CacheKey) -> PathBuf {
        self.file(key).with_extension(LINK_EXTENSION)
    }

    pub(crate) fn read<V, C: DiskCodec<V>>(
        &self,
        key: &CacheKey,
        config: &CacheConfig,
    ) -> Option<(V, CacheClass, Duration, usize, Option<SourceStamp>)> {
        let path = self.file(key);
        let stored = match read::entry::<V, C>(&path, config) {
            Ok(stored) => stored,
            Err(error) => {
                if entry_is_invalid(&error) {
                    self.discard_invalid::<V, C>(key, config);
                }
                return None;
            }
        };
        // Hot idle reads avoid a metadata write; the stored header still
        // decides whether a volatile value has expired.
        if stored
            .header
            .class
            .idle()
            .is_none_or(|ttl| stored.age >= ttl / TOUCH_FRACTION)
        {
            touch_file(&stored.file, &path);
        }
        let stamp = fs::symlink_metadata(&path)
            .ok()
            .and_then(|meta| SourceStamp::of(&meta));
        Some((
            stored.value,
            stored.header.class,
            stored.age,
            stored.bytes,
            stamp,
        ))
    }

    pub(super) fn write<V, C: DiskCodec<V>>(
        &self,
        key: &CacheKey,
        value: &V,
        class: CacheClass,
        config: &CacheConfig,
        wait: Wait,
    ) -> Result<(), NotStored> {
        let Some(value) = C::encode(value, config.disk_bytes) else {
            return Err(NotStored::Refused);
        };
        self.write_encoded(key, &value, class, config, wait)
    }

    pub(crate) fn write_encoded(
        &self,
        key: &CacheKey,
        value: &[u8],
        class: CacheClass,
        config: &CacheConfig,
        wait: Wait,
    ) -> Result<(), NotStored> {
        let path = self.file(key);
        let bytes = header_line(class)?;
        self.publish(&path, [&bytes, value], config, wait)
    }

    /// [`Self::write`] up to the lock: `value`'s entry for `key`, encoded
    /// and written to its temp file, for [`Self::publish_staged`] to admit.
    pub(super) fn stage_value<V, C: DiskCodec<V>>(
        &self,
        key: &CacheKey,
        value: &V,
        class: CacheClass,
        config: &CacheConfig,
        wait: Wait,
    ) -> Result<StagedFile, NotStored> {
        let Some(value) = C::encode(value, config.disk_bytes) else {
            return Err(NotStored::Refused);
        };
        let bytes = header_line(class)?;
        self.stage(&self.file(key), [&bytes, &value], config, wait)
    }

    /// Whether `other` keeps its entries in this store's directory, under
    /// its one lock and accounting.
    pub(super) fn shares_directory(&self, other: &Self) -> bool {
        self.dir == other.dir
    }
}

/// An entry file's first line, its newline included, for `class` stored now.
fn header_line(class: CacheClass) -> Result<Vec<u8>, NotStored> {
    let header = DiskHeader {
        class,
        stored_at_unix: now_unix(),
    };
    let Ok(mut bytes) = serde_json::to_vec(&header) else {
        return Err(NotStored::Refused);
    };
    bytes.push(b'\n');
    Ok(bytes)
}
