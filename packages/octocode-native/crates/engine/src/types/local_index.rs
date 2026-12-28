//! Persistence types and trait for per-directory trigram shards: no source
//! text, and only filters of text a read shows unredacted
//! ([`IndexPersistence::serves_unchanged`]).

use std::path::Path;

use crate::stamp::SourceStamp;

/// Serializable representation of a file's trigram filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersistedFilter {
    Sorted(Box<[u32]>),
    Bloom1K(Box<[u64; 128]>),
    Bloom4K(Box<[u64; 512]>),
    Bloom16K(Box<[u64; 2048]>),
}

/// Persisted index record for one file inside a directory shard: no source
/// text, though a small file's exact trigrams spell much of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedFileIndex {
    pub file_name: String,
    pub stamp: SourceStamp,
    pub ascii_only: bool,
    pub judged_masked: Option<u32>,
    pub line_count: Option<u32>,
    pub sha256: Option<[u8; 32]>,
    pub filter: PersistedFilter,
}

/// Pluggable per-runtime persistence store for [`PersistedFileIndex`] shards.
pub trait IndexPersistence: Send + Sync + std::fmt::Debug {
    /// Load and hydrate `parent_dir`'s persisted shard once into the in-memory
    /// trigram memo.
    fn ensure_directory_loaded(&self, parent_dir: &Path);

    /// Queue an updated file record for `path`, flushed at the end of a scan.
    fn record_file(&self, path: &Path, entry: PersistedFileIndex);

    /// Persist any queued directory shards to disk.
    fn flush(&self);

    /// Whether a read of `path` shows `bytes`, its whole source, as they
    /// are, redacting nothing. A record of bytes no judge has read is kept
    /// on disk only then: a small file's exact trigrams spell most of its
    /// text, so a filter on disk is of text a reply would show.
    fn serves_unchanged(&self, path: &Path, bytes: &[u8]) -> bool;

    /// Process-unique store identifier (`0` for unkeyed test doubles), used to
    /// key per-thread directory-load caches without relying on raw pointer
    /// addresses.
    fn store_id(&self) -> u64 {
        0
    }
}
