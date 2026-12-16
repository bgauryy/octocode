//! Per-directory union Bloom filter and flat file-stamp table accelerating
//! [`super::TrigramQuery::proven_absent_stat_or_known`] over hydrated packs.
//!
//! Soundness (zero false negatives):
//! - [`super::bloom_probe`] masks `(h >> 48) & (WORDS - 1)` with identical bit
//!   positions `(b0, b1, b2)` across `128`, `512`, and `2048` word filters, so
//!   folding any [`Filter`] into a 128-word (`1 KiB`) union Bloom preserves all
//!   set bits (`slot_128 == slot_N & 127`).
//! - `all_ascii_only` is `true` only when every indexed entry in the directory
//!   is ASCII-only, preserving `'k'`/`'s'` Unicode case-folding soundness.
//! - Every directory-level rejection still verifies the target file's own
//!   [`SourceStamp`] (`current == entry.stamp`) and `judged_masked` state; any
//!   unindexed or modified file misses cleanly to the per-file path, and any
//!   live single-file update or eviction drops its parent summary in `O(1)`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::codec::IndexPersistence;
use super::{DIR_SUMMARIES, Filter, TrigramQuery, bloom_probe};
use crate::stamp::SourceStamp;

static HAS_DIR_SUMMARIES: AtomicBool = AtomicBool::new(false);
static DIR_EPOCH: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(super) struct DirFileStamp {
    pub(super) name: Box<str>,
    pub(super) stamp: SourceStamp,
    pub(super) judged_masked: Option<u32>,
}

#[derive(Clone)]
pub(super) struct DirSummary {
    pub(super) all_ascii_only: bool,
    pub(super) union_bloom: Box<[u64; 128]>,
    pub(super) files: Box<[DirFileStamp]>,
}

#[derive(Default)]
pub(super) struct DirBatchBuilder {
    dirs: HashMap<String, PendingDir>,
}

struct PendingDir {
    all_ascii_only: bool,
    union_bloom: Box<[u64; 128]>,
    files: Vec<DirFileStamp>,
}

struct CachedStoreDir {
    query_id: u64,
    store_addr: usize,
    dir: String,
}

struct CachedDirEval {
    epoch: u64,
    query_id: u64,
    dir: String,
    evaluated: Option<(Arc<DirSummary>, bool)>,
}

thread_local! {
    static LAST_STORE_DIR: RefCell<CachedStoreDir> = const {
        RefCell::new(CachedStoreDir {
            query_id: 0,
            store_addr: 0,
            dir: String::new(),
        })
    };
    static LAST_DIR_EVAL: RefCell<CachedDirEval> = const {
        RefCell::new(CachedDirEval {
            epoch: 0,
            query_id: 0,
            dir: String::new(),
            evaluated: None,
        })
    };
}

impl DirSummary {
    fn weight_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(128 * size_of::<u64>())
            .saturating_add(
                self.files
                    .iter()
                    .map(|f| size_of::<DirFileStamp>().saturating_add(f.name.len()))
                    .fold(0usize, usize::saturating_add),
            )
    }

    #[inline]
    fn may_contain(&self, trigram: u32) -> bool {
        let (slot, mask) = bloom_probe::<128>(trigram);
        (self.union_bloom[slot] & mask) == mask
    }

    pub(super) fn admits(&self, query: &TrigramQuery) -> bool {
        for clause in &query.clauses {
            let alts = if !query.fold_unicode || self.all_ascii_only {
                Some(&clause.ascii_alts)
            } else {
                clause.unicode_safe_alts.as_ref()
            };
            let Some(alts) = alts else {
                continue;
            };
            let clause_hit = alts
                .iter()
                .any(|alt| alt.iter().all(|tri| self.may_contain(*tri)));
            if !clause_hit {
                return false;
            }
        }
        true
    }

    #[inline]
    pub(super) fn lookup(&self, file_name: &str) -> Option<&DirFileStamp> {
        let idx = self
            .files
            .binary_search_by(|entry| entry.name.as_ref().cmp(file_name))
            .ok()?;
        self.files.get(idx)
    }
}

pub(super) fn fold_filter_into(union: &mut [u64; 128], filter: &Filter) {
    match filter {
        Filter::Sorted(items) => {
            for &tri in items {
                let (slot, mask) = bloom_probe::<128>(tri);
                union[slot] |= mask;
            }
        }
        Filter::Bloom1K(words) => {
            for (dst, &src) in union.iter_mut().zip(words.iter()) {
                *dst |= src;
            }
        }
        Filter::Bloom4K(words) => {
            for (idx, &src) in words.iter().enumerate() {
                union[idx & 127] |= src;
            }
        }
        Filter::Bloom16K(words) => {
            for (idx, &src) in words.iter().enumerate() {
                union[idx & 127] |= src;
            }
        }
    }
}

impl DirBatchBuilder {
    pub(super) fn record(
        &mut self,
        dir_str: &str,
        name_str: &str,
        stamp: SourceStamp,
        ascii_only: bool,
        judged_masked: Option<u32>,
        filter: &Filter,
    ) {
        let pending = self
            .dirs
            .entry(dir_str.to_owned())
            .or_insert_with(|| PendingDir {
                all_ascii_only: true,
                union_bloom: Box::new([0u64; 128]),
                files: Vec::new(),
            });
        pending.all_ascii_only &= ascii_only;
        fold_filter_into(&mut pending.union_bloom, filter);
        pending.files.push(DirFileStamp {
            name: Box::from(name_str),
            stamp,
            judged_masked,
        });
    }

    pub(super) fn finish(self) {
        if self.dirs.is_empty() {
            return;
        }
        for (dir_str, mut pending) in self.dirs {
            if pending.files.is_empty() {
                continue;
            }
            pending
                .files
                .sort_unstable_by(|a, b| a.name.as_ref().cmp(b.name.as_ref()));
            pending
                .files
                .dedup_by(|a, b| a.name.as_ref() == b.name.as_ref());
            let summary = DirSummary {
                all_ascii_only: pending.all_ascii_only,
                union_bloom: pending.union_bloom,
                files: pending.files.into_boxed_slice(),
            };
            let weight = dir_str.len().saturating_add(summary.weight_bytes());
            let _ = DIR_SUMMARIES.insert(dir_str, summary, weight, None);
        }
        HAS_DIR_SUMMARIES.store(true, Ordering::Relaxed);
        DIR_EPOCH.fetch_add(1, Ordering::Relaxed);
    }
}

pub(super) fn evict_parent(path: &Path) {
    if !HAS_DIR_SUMMARIES.load(Ordering::Relaxed) {
        return;
    }
    if let Some(parent_str) = path.parent().and_then(Path::to_str) {
        DIR_SUMMARIES.remove(parent_str);
        DIR_EPOCH.fetch_add(1, Ordering::Relaxed);
    }
}

/// Ensure `store` has loaded `parent` at most once per `(query_id, parent)` on
/// the current worker thread.
pub(super) fn ensure_dir_loaded_once(query_id: u64, parent: &Path, store: &dyn IndexPersistence) {
    let store_addr = std::ptr::from_ref::<dyn IndexPersistence>(store).cast::<()>() as usize;
    if let Some(parent_str) = parent.to_str() {
        let already = LAST_STORE_DIR.with(|cell| {
            let mut cached = cell.borrow_mut();
            if cached.query_id == query_id
                && cached.store_addr == store_addr
                && cached.dir == parent_str
            {
                return true;
            }
            cached.query_id = query_id;
            cached.store_addr = store_addr;
            cached.dir.clear();
            cached.dir.push_str(parent_str);
            false
        });
        if already {
            return;
        }
    }
    store.ensure_directory_loaded(parent);
}

/// Fast-path directory rejection: when `parent`'s [`DirSummary`] rejects `query`
/// as a whole and holds a matching `(file_name, stamp)` entry, returns
/// `Some((expected_stamp, masked_spans))` without touching the global per-file
/// [`super::TRIGRAMS`] map.
pub(super) fn proven_absent_in_dir(
    query: &TrigramQuery,
    path: &Path,
) -> Option<(SourceStamp, u32)> {
    if !HAS_DIR_SUMMARIES.load(Ordering::Relaxed) || octocode_io::memo::is_cache_bypassed() {
        return None;
    }
    let (parent_str, name_str) = (path.parent()?.to_str()?, path.file_name()?.to_str()?);
    let epoch = DIR_EPOCH.load(Ordering::Relaxed);
    LAST_DIR_EVAL.with(|cell| {
        let mut cached = cell.borrow_mut();
        if cached.epoch != epoch || cached.query_id != query.query_id || cached.dir != parent_str {
            let evaluated = DIR_SUMMARIES.get(parent_str).map(|hit| {
                let rejected = !hit.value.admits(query);
                (hit.value, rejected)
            });
            cached.epoch = epoch;
            cached.query_id = query.query_id;
            cached.dir.clear();
            cached.dir.push_str(parent_str);
            cached.evaluated = evaluated;
        }
        let (summary, rejected) = cached.evaluated.as_ref()?;
        if !*rejected {
            return None;
        }
        let entry = summary.lookup(name_str)?;
        if query.requires_clean_judged && entry.judged_masked.is_none() {
            return None;
        }
        Some((entry.stamp, entry.judged_masked.unwrap_or(0)))
    })
}
