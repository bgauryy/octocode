//! Per-directory binary shard store for source-free trigram and judgment
//! metadata (`cache/local-index-v1`).
//!
//! Hydrates one shard per directory into [`octocode_engine::search::trigram_index`]
//! on cold start, eliminating per-file `open()` + `read()` + secret-judge passes
//! on settled, non-matching files across process invocations.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use octocode_engine::digest::sha256;
use octocode_engine::search::trigram_index::{
    IndexPersistence, PersistedFileIndex, decode_directory_shard, encode_directory_shard,
    hydrate_directory_entries,
};
use octocode_io::atomic::{create_private_dir_all, write_atomic};
use octocode_io::read::read_file_limited;

/// Maximum shard size read from disk (16 MiB).
const MAX_SHARD_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum entries retained in a single directory shard (caps pathological flat dirs).
const MAX_ENTRIES_PER_DIR: usize = 4_096;

/// Persistent per-directory shard store rooted at `cache/local-index-v1`.
#[derive(Debug)]
pub struct LocalIndexStore {
    root: PathBuf,
    loaded_dirs: Mutex<HashSet<PathBuf>>,
    dirty_dirs: Mutex<HashMap<PathBuf, BTreeMap<String, PersistedFileIndex>>>,
}

impl LocalIndexStore {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            loaded_dirs: Mutex::new(HashSet::new()),
            dirty_dirs: Mutex::new(HashMap::new()),
        }
    }

    pub fn reset(&self) {
        self.loaded_dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.dirty_dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn shard_path(&self, parent_dir: &Path) -> PathBuf {
        let hex = sha256(parent_dir.to_string_lossy().as_bytes());
        let bucket = hex.get(..2).unwrap_or("00");
        self.root.join(bucket).join(format!("{hex}.bin"))
    }

    fn read_existing_map(&self, parent_dir: &Path) -> BTreeMap<String, PersistedFileIndex> {
        let shard = self.shard_path(parent_dir);
        let Ok(Some(bytes)) = read_file_limited(&shard, MAX_SHARD_BYTES) else {
            return BTreeMap::new();
        };
        let Some(entries) = decode_directory_shard(&bytes) else {
            return BTreeMap::new();
        };
        entries
            .into_iter()
            .map(|entry| (entry.file_name.clone(), entry))
            .collect()
    }
}

impl IndexPersistence for LocalIndexStore {
    fn ensure_directory_loaded(&self, parent_dir: &Path) {
        {
            let loaded = self
                .loaded_dirs
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if loaded.contains(parent_dir) {
                return;
            }
        }
        let shard = self.shard_path(parent_dir);
        let decoded = read_file_limited(&shard, MAX_SHARD_BYTES)
            .ok()
            .flatten()
            .and_then(|bytes| decode_directory_shard(&bytes));
        {
            let mut loaded = self
                .loaded_dirs
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !loaded.insert(parent_dir.to_path_buf()) {
                return;
            }
        }
        if let Some(entries) = decoded {
            hydrate_directory_entries(parent_dir, entries);
        }
    }

    fn record_file(&self, path: &Path, entry: PersistedFileIndex) {
        let Some(parent) = path.parent() else {
            return;
        };
        let mut dirty = self
            .dirty_dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let dir_map = dirty.entry(parent.to_path_buf()).or_default();
        if dir_map.len() < MAX_ENTRIES_PER_DIR || dir_map.contains_key(&entry.file_name) {
            dir_map.insert(entry.file_name.clone(), entry);
        }
    }

    fn flush(&self) {
        let pending = {
            let mut dirty = self
                .dirty_dirs
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if dirty.is_empty() {
                return;
            }
            std::mem::take(&mut *dirty)
        };
        for (parent_dir, updates) in pending {
            let mut merged = self.read_existing_map(&parent_dir);
            for (name, entry) in updates {
                if merged.len() < MAX_ENTRIES_PER_DIR || merged.contains_key(&name) {
                    merged.insert(name, entry);
                }
            }
            let list: Vec<PersistedFileIndex> = merged.into_values().collect();
            let encoded = encode_directory_shard(&list);
            let target = self.shard_path(&parent_dir);
            let Some(bucket_dir) = target.parent() else {
                continue;
            };
            if create_private_dir_all(bucket_dir).is_err() {
                continue;
            }
            let _ = write_atomic(&target, &encoded, false);
        }
    }
}
