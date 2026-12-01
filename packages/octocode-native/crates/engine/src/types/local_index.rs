//! Persistence types and trait for source-free per-directory trigram shards.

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

/// Source-free persisted index record for one file inside a directory shard.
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
}
