//! Persistent `(mtime_ns, byte_len)` workspace symbol cache (`T6b` / `V3`) avoiding disk reads
//! on unchanged files and re-walking unchanged directory trees.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::UNIX_EPOCH;

use super::{has_hidden_dir_component, is_symbol_ext};

pub const MAX_CACHED_SYMBOL_FILES: usize = 50_000;
const MAX_WALK_CACHE_ENTRIES: usize = 64;

/// Cached per-file symbol entries: `(1-based line, kind, symbol_name)`.
pub type CachedSymbols = Arc<[(u32, &'static str, String)]>;

/// `(mtime_ns, byte_len)` metadata key for one source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub mtime_ns: u128,
    pub byte_len: u64,
}

/// Cache hit and disk read counters reported per workspace symbol scan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanCacheStats {
    pub cache_hits: usize,
    pub disk_reads: usize,
}

/// Candidate file list returned from the walk cache (shared zero-copy for single-root scans).
pub enum CandidateList {
    Shared(Arc<[(PathBuf, String)]>),
    Owned(Vec<(PathBuf, String)>),
}

impl CandidateList {
    pub(crate) fn as_slice(&self) -> &[(PathBuf, String)] {
        match self {
            Self::Shared(arc) => arc,
            Self::Owned(vec) => vec,
        }
    }
}

struct CachedFile {
    stamp: FileStamp,
    symbols: CachedSymbols,
    last_gen: u64,
}

struct WalkCacheEntry {
    dir_stamps: Vec<(PathBuf, u128)>,
    ignore_stamps: Vec<(PathBuf, FileStamp)>,
    /// Code candidates occupy `[..code_len]`, Markdown candidates occupy `[code_len..]`.
    combined: Arc<[(PathBuf, String)]>,
    code_len: usize,
    last_gen: std::sync::atomic::AtomicU64,
}

impl WalkCacheEntry {
    fn is_valid(&self) -> bool {
        super::map_bounded_parallel(&self.dir_stamps, |(dir, mtime)| {
            file_stamp(dir).map(|s| s.mtime_ns) == Some(*mtime)
        })
        .into_iter()
        .all(|valid| valid)
            && self
                .ignore_stamps
                .iter()
                .all(|(path, expected)| file_stamp(path) == Some(*expected))
    }
}

#[derive(Default)]
struct SymbolCacheInner {
    entries: HashMap<PathBuf, CachedFile>,
    walks: HashMap<(PathBuf, Vec<String>), Arc<WalkCacheEntry>>,
    generation: u64,
}

impl SymbolCacheInner {
    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn evict_entries_if_full(&mut self) {
        if self.entries.len() < MAX_CACHED_SYMBOL_FILES {
            return;
        }
        let mut oldest: Vec<(u64, PathBuf)> = self
            .entries
            .iter()
            .map(|(k, v)| (v.last_gen, k.clone()))
            .collect();
        let drop_count = oldest.len() / 2;
        oldest.select_nth_unstable_by_key(drop_count, |(g, _)| *g);
        for (_, key) in oldest.into_iter().take(drop_count) {
            self.entries.remove(&key);
        }
    }

    fn evict_walks_if_full(&mut self) {
        if self.walks.len() >= MAX_WALK_CACHE_ENTRIES
            && let Some(key) = self
                .walks
                .iter()
                .min_by_key(|(_, e)| e.last_gen.load(std::sync::atomic::Ordering::Relaxed))
                .map(|(k, _)| k.clone())
        {
            self.walks.remove(&key);
        }
    }
}

static GLOBAL_SYMBOL_CACHE: OnceLock<SymbolIndexCache> = OnceLock::new();

/// Bounded in-memory `(mtime_ns, byte_len)` symbol index cache shared across scans.
#[derive(Default)]
pub struct SymbolIndexCache {
    inner: Mutex<SymbolCacheInner>,
}

impl SymbolIndexCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn global() -> &'static Self {
        GLOBAL_SYMBOL_CACHE.get_or_init(Self::new)
    }

    /// Looks up a batch of candidate files against their observed [`FileStamp`]s in one lock.
    pub(crate) fn lookup_batch(
        &self,
        candidates: &[(PathBuf, String)],
        stamps: &[Option<FileStamp>],
    ) -> (Vec<Option<CachedSymbols>>, Vec<(usize, FileStamp)>, usize) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = inner.next_generation();
        let mut resolved = Vec::with_capacity(candidates.len());
        let mut misses = Vec::new();
        let mut cache_hits = 0usize;

        for (idx, ((full, _), stamp_opt)) in candidates.iter().zip(stamps.iter()).enumerate() {
            let Some(stamp) = *stamp_opt else {
                resolved.push(None);
                continue;
            };
            if let Some(entry) = inner.entries.get_mut(full)
                && entry.stamp == stamp
            {
                entry.last_gen = generation;
                resolved.push(Some(Arc::clone(&entry.symbols)));
                cache_hits += 1;
            } else {
                resolved.push(None);
                misses.push((idx, stamp));
            }
        }
        (resolved, misses, cache_hits)
    }

    /// Inserts newly parsed files under one lock, enforcing [`MAX_CACHED_SYMBOL_FILES`].
    pub(crate) fn insert_batch(&self, items: Vec<(PathBuf, FileStamp, CachedSymbols)>) {
        if items.is_empty() {
            return;
        }
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = inner.next_generation();
        for (path, stamp, symbols) in items {
            if !inner.entries.contains_key(&path) && inner.entries.len() >= MAX_CACHED_SYMBOL_FILES
            {
                inner.evict_entries_if_full();
            }
            inner.entries.insert(
                path,
                CachedFile {
                    stamp,
                    symbols,
                    last_gen: generation,
                },
            );
        }
    }

    /// Returns cached symbol candidates for `roots`, re-walking only changed directory trees.
    pub(crate) fn collect_candidates(
        &self,
        roots: &[(PathBuf, String)],
        exclude_globs: &[String],
    ) -> CandidateList {
        if let [(root, _)] = roots {
            return self.walk_for_root(root, exclude_globs).map_or_else(
                || CandidateList::Owned(Vec::new()),
                |entry| CandidateList::Shared(Arc::clone(&entry.combined)),
            );
        }
        let mut code_candidates = Vec::new();
        let mut md_candidates = Vec::new();
        for (root, root_name) in roots {
            let Some(entry) = self.walk_for_root(root, exclude_globs) else {
                continue;
            };
            for (full, rel) in &entry.combined[..entry.code_len] {
                code_candidates.push((full.clone(), format!("{root_name}/{rel}")));
            }
            for (full, rel) in &entry.combined[entry.code_len..] {
                md_candidates.push((full.clone(), format!("{root_name}/{rel}")));
            }
        }
        code_candidates.extend(md_candidates);
        CandidateList::Owned(code_candidates)
    }

    fn walk_for_root(&self, root: &Path, exclude_globs: &[String]) -> Option<Arc<WalkCacheEntry>> {
        let key = (root.to_path_buf(), exclude_globs.to_vec());
        let cached = {
            let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            inner.walks.get(&key).cloned()
        };
        if let Some(entry) = cached
            && entry.is_valid()
        {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            entry.last_gen.store(
                inner.next_generation(),
                std::sync::atomic::Ordering::Relaxed,
            );
            return Some(entry);
        }
        let mut built = build_walk_entry(root, exclude_globs)?;
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        built.last_gen = inner.next_generation().into();
        inner.evict_walks_if_full();
        let stamped = Arc::new(built);
        inner.walks.insert(key, Arc::clone(&stamped));
        Some(stamped)
    }
}

/// Reads `(mtime_ns, byte_len)` for `path` via `std::fs::metadata`.
pub(crate) fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(FileStamp {
        mtime_ns,
        byte_len: meta.len(),
    })
}

fn build_walk_entry(root: &Path, exclude_globs: &[String]) -> Option<WalkCacheEntry> {
    let files = tiny_search::files_filtered(root, exclude_globs).ok()?;
    let mut dir_set: HashSet<PathBuf> = HashSet::from([root.to_path_buf()]);
    let mut ignore_stamps: Vec<(PathBuf, FileStamp)> = Vec::new();
    let mut code: Vec<(PathBuf, String)> = Vec::new();
    let mut md: Vec<(PathBuf, String)> = Vec::new();

    for rel in files {
        let full = root.join(&rel);
        let mut cur = full.parent();
        while let Some(dir) = cur {
            if !dir.starts_with(root) || !dir_set.insert(dir.to_path_buf()) || dir == root {
                break;
            }
            cur = dir.parent();
        }
        let is_ignore = rel
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| matches!(n, ".gitignore" | ".ignore" | ".rgignore"));
        if is_ignore && let Some(stamp) = file_stamp(&full) {
            ignore_stamps.push((full, stamp));
            continue;
        }
        let ext = rel.extension().and_then(|e| e.to_str()).unwrap_or("");
        if has_hidden_dir_component(&rel) || !is_symbol_ext(ext) {
            continue;
        }
        let rel_display = rel.to_string_lossy().into_owned();
        if ext.eq_ignore_ascii_case("md") {
            md.push((full, rel_display));
        } else {
            code.push((full, rel_display));
        }
    }

    record_empty_subdirs(&mut dir_set);
    let dir_stamps = dir_set
        .into_iter()
        .filter_map(|dir| file_stamp(&dir).map(|s| (dir, s.mtime_ns)))
        .collect();
    let code_len = code.len();
    code.extend(md);
    Some(WalkCacheEntry {
        dir_stamps,
        ignore_stamps,
        combined: Arc::from(code),
        code_len,
        last_gen: 0.into(),
    })
}

fn record_empty_subdirs(dir_set: &mut HashSet<PathBuf>) {
    let existing: Vec<PathBuf> = dir_set.iter().cloned().collect();
    for dir in existing {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().ok().is_some_and(|ft| ft.is_dir()) {
                continue;
            }
            let hidden = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with('.'));
            let child = entry.path();
            if !hidden
                && !dir_set.contains(&child)
                && std::fs::read_dir(&child)
                    .ok()
                    .is_some_and(|mut it| it.next().is_none())
            {
                dir_set.insert(child);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::scan_workspace_symbols_cached;
    use super::*;

    #[test]
    fn v3_symbol_cache_avoids_disk_reads_on_warm_scan_and_invalidates_single_edit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for pkg in 0..10 {
            std::fs::create_dir_all(root.join(format!("src/pkg_{pkg:02}"))).unwrap();
        }
        for i in 0..1_000 {
            let path = root.join(format!("src/pkg_{:02}/file_{i:04}.rs", i / 100));
            std::fs::write(path, format!("pub fn sym_{i:04}() {{}}\n")).unwrap();
        }

        let cache = SymbolIndexCache::new();
        let roots = vec![(root.to_path_buf(), "v3".to_owned())];

        let (cold, cold_meta, cold_stats) =
            scan_workspace_symbols_cached(&roots, &[], Some("sym_0500"), &cache);
        assert_eq!(cold_stats.disk_reads, 1_000);
        assert_eq!(cold_stats.cache_hits, 0);
        assert_eq!(cold_meta.scanned_files, 1_000);
        assert!(cold.iter().any(|s| s.name == "sym_0500"));

        let started = Instant::now();
        let (warm, warm_meta, warm_stats) =
            scan_workspace_symbols_cached(&roots, &[], Some("sym_0500"), &cache);
        let elapsed = started.elapsed();
        assert_eq!(warm_stats.disk_reads, 0);
        assert_eq!(warm_stats.cache_hits, 1_000);
        assert_eq!(warm_meta.scanned_files, 1_000);
        assert!(warm.iter().any(|s| s.name == "sym_0500"));
        assert!(elapsed < Duration::from_millis(15), "warm: {elapsed:?}");

        let target = root.join("src/pkg_05/file_0500.rs");
        std::fs::write(&target, "pub fn sym_0500_updated_v2() {}\n").unwrap();
        let (inc, inc_meta, inc_stats) =
            scan_workspace_symbols_cached(&roots, &[], Some("sym_0500_updated_v2"), &cache);
        assert_eq!(inc_stats.disk_reads, 1);
        assert_eq!(inc_stats.cache_hits, 999);
        assert_eq!(inc_meta.scanned_files, 1_000);
        assert_eq!(inc.len(), 1);
        assert_eq!(inc[0].name, "sym_0500_updated_v2");
    }
}

#[cfg(test)]
#[path = "cache_recency_tests.rs"]
mod recency_tests;
