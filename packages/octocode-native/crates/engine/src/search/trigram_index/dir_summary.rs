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
use super::{
    BLOOM_1K_MAX_UNIQUE, BLOOM_4K_MAX_UNIQUE, DIR_SUMMARIES, Filter, TrigramQuery, bloom_probe,
};
use crate::stamp::SourceStamp;
use foldhash::fast::FixedState;

static HAS_DIR_SUMMARIES: AtomicBool = AtomicBool::new(false);
static DIR_EPOCH: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(super) struct DirFileStamp {
    pub(super) name: Box<str>,
    pub(super) stamp: SourceStamp,
    pub(super) judged_masked: Option<u32>,
}

#[derive(Clone)]
pub(super) enum DirBloom {
    Bloom1K(Box<[u64; 128]>),
    Bloom4K(Box<[u64; 512]>),
    Bloom16K(Box<[u64; 2048]>),
}

impl DirBloom {
    fn weight_bytes(&self) -> usize {
        match self {
            Self::Bloom1K(_) => 128 * size_of::<u64>(),
            Self::Bloom4K(_) => 512 * size_of::<u64>(),
            Self::Bloom16K(_) => 2048 * size_of::<u64>(),
        }
    }

    #[inline]
    fn may_contain(&self, trigram: u32) -> bool {
        match self {
            Self::Bloom1K(words) => {
                let (slot, mask) = bloom_probe::<128>(trigram);
                (words[slot] & mask) == mask
            }
            Self::Bloom4K(words) => {
                let (slot, mask) = bloom_probe::<512>(trigram);
                (words[slot] & mask) == mask
            }
            Self::Bloom16K(words) => {
                let (slot, mask) = bloom_probe::<2048>(trigram);
                (words[slot] & mask) == mask
            }
        }
    }

    fn set_and_total_bits(&self) -> (usize, usize) {
        let slice: &[u64] = match self {
            Self::Bloom1K(w) => w.as_slice(),
            Self::Bloom4K(w) => w.as_slice(),
            Self::Bloom16K(w) => w.as_slice(),
        };
        let set = slice.iter().map(|w| w.count_ones() as usize).sum();
        (set, slice.len() * 64)
    }

    /// True when more than 75% of bits are set (saturated union Bloom that
    /// would falsely accept almost every query and waste RAM/probes).
    fn is_saturated(&self) -> bool {
        let (set, total) = self.set_and_total_bits();
        set.saturating_mul(4) > total.saturating_mul(3)
    }

    /// Narrow this union Bloom to at most `target_words` (`128` or `512`) by
    /// lossless bit folding (`slot_N == slot_M & (N - 1)`).
    fn fold_down_to(&mut self, target_words: usize) {
        match (target_words, &*self) {
            (128, Self::Bloom4K(words)) => {
                let mut dst = Box::new([0u64; 128]);
                for (idx, &src) in words.iter().enumerate() {
                    dst[idx & 127] |= src;
                }
                *self = Self::Bloom1K(dst);
            }
            (128, Self::Bloom16K(words)) => {
                let mut dst = Box::new([0u64; 128]);
                for (idx, &src) in words.iter().enumerate() {
                    dst[idx & 127] |= src;
                }
                *self = Self::Bloom1K(dst);
            }
            (512, Self::Bloom16K(words)) => {
                let mut dst = Box::new([0u64; 512]);
                for (idx, &src) in words.iter().enumerate() {
                    dst[idx & 511] |= src;
                }
                *self = Self::Bloom4K(dst);
            }
            _ => {}
        }
    }

    fn fold_filter(&mut self, filter: &Filter) {
        match filter {
            Filter::Sorted(items) => match self {
                Self::Bloom1K(words) => {
                    for &tri in items {
                        let (slot, mask) = bloom_probe::<128>(tri);
                        words[slot] |= mask;
                    }
                }
                Self::Bloom4K(words) => {
                    for &tri in items {
                        let (slot, mask) = bloom_probe::<512>(tri);
                        words[slot] |= mask;
                    }
                }
                Self::Bloom16K(words) => {
                    for &tri in items {
                        let (slot, mask) = bloom_probe::<2048>(tri);
                        words[slot] |= mask;
                    }
                }
            },
            Filter::Bloom1K(src) => {
                self.fold_down_to(128);
                if let Self::Bloom1K(dst) = self {
                    for (d, &s) in dst.iter_mut().zip(src.iter()) {
                        *d |= s;
                    }
                }
            }
            Filter::Bloom4K(src) => {
                self.fold_down_to(512);
                match self {
                    Self::Bloom1K(dst) => {
                        for (idx, &s) in src.iter().enumerate() {
                            dst[idx & 127] |= s;
                        }
                    }
                    Self::Bloom4K(dst) => {
                        for (d, &s) in dst.iter_mut().zip(src.iter()) {
                            *d |= s;
                        }
                    }
                    Self::Bloom16K(_) => {}
                }
            }
            Filter::Bloom16K(src) => match self {
                Self::Bloom1K(dst) => {
                    for (idx, &s) in src.iter().enumerate() {
                        dst[idx & 127] |= s;
                    }
                }
                Self::Bloom4K(dst) => {
                    for (idx, &s) in src.iter().enumerate() {
                        dst[idx & 511] |= s;
                    }
                }
                Self::Bloom16K(dst) => {
                    for (d, &s) in dst.iter_mut().zip(src.iter()) {
                        *d |= s;
                    }
                }
            },
        }
    }

    /// Compact an oversized sparse union Bloom down to a smaller size when
    /// occupancy stays well below 25%.
    fn compact_if_sparse(&mut self) {
        let (set, _) = self.set_and_total_bits();
        match self {
            Self::Bloom16K(_) if set <= 2048 => self.fold_down_to(128),
            Self::Bloom16K(_) if set <= 8192 => self.fold_down_to(512),
            Self::Bloom4K(_) if set <= 2048 => self.fold_down_to(128),
            _ => {}
        }
    }
}

#[derive(Clone)]
pub(super) struct DirSummary {
    pub(super) all_ascii_only: bool,
    pub(super) union_bloom: DirBloom,
    pub(super) files: Box<[DirFileStamp]>,
}

/// Deferred directory union-Bloom accumulator: avoids allocating a 16 KiB
/// `Bloom16K` buffer on sparse directories that contain only `Filter::Sorted`
/// files by buffering raw trigrams until either `finish()` sizes the exact
/// filter or a `Bloom*` file arrives.
enum PendingBloom {
    Sorted(Vec<u32>),
    Bloom(DirBloom),
}

impl PendingBloom {
    fn from_first(filter: &Filter) -> Self {
        match filter {
            Filter::Sorted(items) => Self::Sorted(items.to_vec()),
            Filter::Bloom1K(src) => Self::Bloom(DirBloom::Bloom1K(src.clone())),
            Filter::Bloom4K(src) => Self::Bloom(DirBloom::Bloom4K(src.clone())),
            Filter::Bloom16K(src) => Self::Bloom(DirBloom::Bloom16K(src.clone())),
        }
    }

    fn fold_filter(&mut self, filter: &Filter) {
        match (self, filter) {
            (this @ Self::Sorted(_), Filter::Sorted(items)) => {
                if let Self::Sorted(buf) = this {
                    buf.extend_from_slice(items);
                    if buf.len() > BLOOM_1K_MAX_UNIQUE {
                        let bloom = Self::materialize_sorted(buf, 512);
                        *this = Self::Bloom(bloom);
                    }
                }
            }
            (this @ Self::Sorted(_), other) => {
                let mut bloom = match other {
                    Filter::Bloom1K(_) => DirBloom::Bloom1K(Box::new([0u64; 128])),
                    Filter::Bloom4K(_) => DirBloom::Bloom4K(Box::new([0u64; 512])),
                    Filter::Bloom16K(_) | Filter::Sorted(_) => {
                        DirBloom::Bloom16K(Box::new([0u64; 2048]))
                    }
                };
                if let Self::Sorted(buf) = this {
                    Self::fold_trigrams_into(&mut bloom, buf);
                }
                bloom.fold_filter(other);
                *this = Self::Bloom(bloom);
            }
            (Self::Bloom(bloom), other) => bloom.fold_filter(other),
        }
    }

    fn fold_trigrams_into(bloom: &mut DirBloom, items: &[u32]) {
        match bloom {
            DirBloom::Bloom1K(words) => {
                for &tri in items {
                    let (slot, mask) = bloom_probe::<128>(tri);
                    words[slot] |= mask;
                }
            }
            DirBloom::Bloom4K(words) => {
                for &tri in items {
                    let (slot, mask) = bloom_probe::<512>(tri);
                    words[slot] |= mask;
                }
            }
            DirBloom::Bloom16K(words) => {
                for &tri in items {
                    let (slot, mask) = bloom_probe::<2048>(tri);
                    words[slot] |= mask;
                }
            }
        }
    }

    fn materialize_sorted(items: &[u32], target_words: usize) -> DirBloom {
        let mut bloom = match target_words {
            128 => DirBloom::Bloom1K(Box::new([0u64; 128])),
            512 => DirBloom::Bloom4K(Box::new([0u64; 512])),
            _ => DirBloom::Bloom16K(Box::new([0u64; 2048])),
        };
        Self::fold_trigrams_into(&mut bloom, items);
        bloom
    }

    fn into_bloom(self) -> DirBloom {
        match self {
            Self::Sorted(mut items) => {
                items.sort_unstable();
                items.dedup();
                let words = if items.len() <= BLOOM_1K_MAX_UNIQUE {
                    128
                } else if items.len() <= BLOOM_4K_MAX_UNIQUE {
                    512
                } else {
                    2048
                };
                Self::materialize_sorted(&items, words)
            }
            Self::Bloom(mut bloom) => {
                bloom.compact_if_sparse();
                bloom
            }
        }
    }
}

#[derive(Default)]
pub(super) struct DirBatchBuilder {
    dirs: HashMap<String, PendingDir, FixedState>,
}

struct PendingDir {
    all_ascii_only: bool,
    union_bloom: PendingBloom,
    files: Vec<DirFileStamp>,
}

/// Both worker-local caches depend on directory updates and budget clears.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CacheEpoch {
    pub(super) directory: u64,
    pub(super) memory: u64,
}

impl CacheEpoch {
    const EMPTY: Self = Self {
        directory: 0,
        memory: 0,
    };

    fn current() -> Self {
        Self {
            directory: DIR_EPOCH.load(Ordering::Acquire),
            memory: crate::memory::MEMORY.clear_epoch(),
        }
    }
}

struct CachedStoreDir {
    epoch: CacheEpoch,
    query_id: u64,
    store_id: u64,
    dir: String,
}

struct CachedDirEval {
    epoch: CacheEpoch,
    query_id: u64,
    dir: String,
    evaluated: Option<(Arc<DirSummary>, bool)>,
}

thread_local! {
    static LAST_STORE_DIR: RefCell<CachedStoreDir> = const {
        RefCell::new(CachedStoreDir {
            epoch: CacheEpoch::EMPTY,
            query_id: 0,
            store_id: 0,
            dir: String::new(),
        })
    };
    static LAST_DIR_EVAL: RefCell<CachedDirEval> = const {
        RefCell::new(CachedDirEval {
            epoch: CacheEpoch::EMPTY,
            query_id: 0,
            dir: String::new(),
            evaluated: None,
        })
    };
}

impl DirSummary {
    fn weight_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.union_bloom.weight_bytes())
            .saturating_add(
                self.files
                    .iter()
                    .map(|f| size_of::<DirFileStamp>().saturating_add(f.name.len()))
                    .fold(0usize, usize::saturating_add),
            )
    }

    #[inline]
    fn may_contain(&self, trigram: u32) -> bool {
        self.union_bloom.may_contain(trigram)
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
        if let Some(pending) = self.dirs.get_mut(dir_str) {
            pending.all_ascii_only &= ascii_only;
            pending.union_bloom.fold_filter(filter);
            pending.files.push(DirFileStamp {
                name: Box::from(name_str),
                stamp,
                judged_masked,
            });
            return;
        }
        let mut files = Vec::with_capacity(4);
        files.push(DirFileStamp {
            name: Box::from(name_str),
            stamp,
            judged_masked,
        });
        self.dirs.insert(
            dir_str.to_owned(),
            PendingDir {
                all_ascii_only: ascii_only,
                union_bloom: PendingBloom::from_first(filter),
                files,
            },
        );
    }

    pub(super) fn finish(self) {
        if self.dirs.is_empty() {
            return;
        }
        let mut inserted_any = false;
        for (dir_str, mut pending) in self.dirs {
            if pending.files.is_empty() {
                continue;
            }
            let union_bloom = pending.union_bloom.into_bloom();
            // Bypass saturated union Blooms (>75% bit occupancy): fall through
            // directly to per-file filters instead of wasting memory and probes.
            if union_bloom.is_saturated() {
                DIR_SUMMARIES.remove(&dir_str);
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
                union_bloom,
                files: pending.files.into_boxed_slice(),
            };
            let weight = dir_str.len().saturating_add(summary.weight_bytes());
            let _ = DIR_SUMMARIES.insert(dir_str, summary, weight, None);
            inserted_any = true;
        }
        if inserted_any {
            HAS_DIR_SUMMARIES.store(true, Ordering::Release);
        }
        DIR_EPOCH.fetch_add(1, Ordering::Release);
    }
}

pub(super) fn evict_parent(path: &Path) {
    if HAS_DIR_SUMMARIES.load(Ordering::Acquire)
        && let Some(parent_str) = path.parent().and_then(Path::to_str)
    {
        DIR_SUMMARIES.remove(parent_str);
    }
    // Always advance `DIR_EPOCH` AFTER removing any stale `DirSummary` so no
    // concurrent reader observing the bumped epoch can re-cache the removed
    // summary, and per-thread `LAST_STORE_DIR` caches invalidate cleanly.
    DIR_EPOCH.fetch_add(1, Ordering::Release);
}

/// Ensure `store` has loaded `parent` at most once per
/// `(epoch, query_id, store_id, parent)` on the current worker thread.
pub(super) fn ensure_dir_loaded_once(query_id: u64, parent: &Path, store: &dyn IndexPersistence) {
    ensure_dir_loaded_at(query_id, parent, store, CacheEpoch::current);
}

pub(super) fn ensure_dir_loaded_at(
    query_id: u64,
    parent: &Path,
    store: &dyn IndexPersistence,
    epoch: impl FnOnce() -> CacheEpoch,
) {
    let store_id = store.store_id();
    if query_id != 0
        && store_id != 0
        && !octocode_io::memo::is_cache_bypassed()
        && let Some(parent_str) = parent.to_str()
    {
        let epoch = epoch();
        let already = LAST_STORE_DIR.with(|cell| {
            let mut cached = cell.borrow_mut();
            if cached.epoch == epoch
                && cached.query_id == query_id
                && cached.store_id == store_id
                && cached.dir == parent_str
            {
                return true;
            }
            cached.epoch = epoch;
            cached.query_id = query_id;
            cached.store_id = store_id;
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
    proven_absent_at(query, path, CacheEpoch::current)
}

pub(super) fn proven_absent_at(
    query: &TrigramQuery,
    path: &Path,
    epoch: impl FnOnce() -> CacheEpoch,
) -> Option<(SourceStamp, u32)> {
    if !HAS_DIR_SUMMARIES.load(Ordering::Acquire) || octocode_io::memo::is_cache_bypassed() {
        return None;
    }
    let (parent_str, name_str) = (path.parent()?.to_str()?, path.file_name()?.to_str()?);
    let epoch = epoch();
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
