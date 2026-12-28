//! Top-level-subtree `zerocopy` `.pack` store for trigram and judgment
//! metadata (`cache/local-index/<workspace_id>/<bucket>.pack`): no source
//! text, and only filters of text a read shows unredacted
//! ([`IndexPersistence::serves_unchanged`]).
//!
//! Routes each workspace into `<= 64` subtree packfiles derived from the
//! top-level relative directory component, hydrates cold packs under per-pack
//! single-flight coordination backed by [`octocode_engine::memory::MEMORY`],
//! unlinks corrupt packs on `crc32fast`/bounds failure, backs off for `60s` on
//! read-only or full filesystems, and merges dirty packs in parallel under
//! short advisory `.pack.lock` files. A file whose path a reply shows
//! redacted is indexed in memory only (`shown_as_is`).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crc32fast::Hasher as Crc32Hasher;
use foldhash::fast::FixedState;
use octocode_engine::digest::sha256;
use octocode_engine::search::trigram_index::{
    IndexPersistence, PackView, PersistedFileIndex, SubtreeDirEntries, encode_merged_subtree_pack,
    encode_subtree_pack, hydrate_subtree_pack,
};
use octocode_engine::stamp::Proof;
use octocode_io::atomic::{create_private_dir_all, write_atomic};
use octocode_io::lock::{
    LOCK_POLL, LockError, LockedFile, lock_path_within, lock_within, open_lock_file,
};
use octocode_io::memo::{CostTier, Memo};
use octocode_io::read::{read_file_limited, read_string_limited};
use parking_lot::{Condvar, Mutex};

use super::disk::REUSE_LOCK_WAIT;

/// Bounded read ceiling for a single `.pack` file (`64 MiB`).
const PACK_READ_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum `.pack` buckets per workspace (`00.pack` .. `3f.pack`).
pub const WORKSPACE_PACK_BUCKETS: u8 = 64;

/// Lower bound for default `local-index` disk budget (`1 MiB`).
pub const LOCAL_INDEX_MIN_BYTES_FLOOR: u64 = 1024 * 1024;

/// Upper bound for default `local-index` disk budget (`128 MiB`).
pub const LOCAL_INDEX_MAX_BYTES_CEILING: u64 = 128 * 1024 * 1024;

/// Monotonic stamp file written under `$OCTOCODE_HOME/cache/.cache-epoch` on `cache clear`.
pub const CACHE_EPOCH_FILE: &str = ".cache-epoch";
const CACHE_EPOCH_LOCK_FILE: &str = ".cache-epoch.lock";
const ROOT_MARKER: &str = ".root";

const WORKSPACE_MARKERS: [&str; 5] = [".git", ".jj", ".hg", ".svn", ".octocoderc"];

/// Path of the cross-process cache invalidation epoch file under `home`.
#[must_use]
pub fn cache_epoch_path(home: &Path) -> PathBuf {
    home.join("cache").join(CACHE_EPOCH_FILE)
}

/// Read the current monotonic cache epoch under `home` (`0` when absent or unreadable).
#[must_use]
pub fn read_cache_epoch(home: &Path) -> u64 {
    read_cache_epoch_at(&cache_epoch_path(home))
}

pub(crate) fn read_cache_epoch_at(epoch_path: &Path) -> u64 {
    if std::fs::symlink_metadata(epoch_path).is_err() {
        return 0;
    }
    let Ok(Some(text)) = read_string_limited(epoch_path, 64) else {
        return 0;
    };
    text.trim().parse::<u64>().unwrap_or(0)
}

/// Atomically advance `$OCTOCODE_HOME/cache/.cache-epoch` to a strictly larger monotonic value.
pub fn bump_cache_epoch(home: &Path) -> std::io::Result<u64> {
    static PROCESS_EPOCH_SEQ: AtomicU64 = AtomicU64::new(0);

    let cache_dir = home.join("cache");
    create_private_dir_all(&cache_dir)?;
    let lock_path = cache_dir.join(CACHE_EPOCH_LOCK_FILE);
    let _guard = open_lock_file(&lock_path)
        .ok()
        .and_then(|file| lock_within(file, REUSE_LOCK_WAIT, LOCK_POLL).ok());

    let epoch_path = cache_dir.join(CACHE_EPOCH_FILE);
    let prev_disk = read_cache_epoch_at(&epoch_path);
    let wall_ns = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(1, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX - 1)
        })
        .max(1);
    let prev_mem = PROCESS_EPOCH_SEQ.load(Ordering::Acquire);
    let next = prev_disk.max(prev_mem).saturating_add(1).max(wall_ns);
    PROCESS_EPOCH_SEQ.fetch_max(next, Ordering::AcqRel);

    let payload = format!("{next}\n");
    write_atomic(&epoch_path, payload.as_bytes(), false)?;
    Ok(next)
}

#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "60s write-error circuit-breaker cooldown for read-only or full sandboxes; never cuts evidence"
    )
)]
const WRITE_BACKOFF: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
struct PackCoord {
    workspace_id: Arc<str>,
    workspace_root: Option<Arc<Path>>,
    bucket: u8,
}

impl PartialEq for PackCoord {
    fn eq(&self, other: &Self) -> bool {
        self.bucket == other.bucket && self.workspace_id == other.workspace_id
    }
}

impl Eq for PackCoord {}

impl PartialOrd for PackCoord {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PackCoord {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.workspace_id
            .cmp(&other.workspace_id)
            .then_with(|| self.bucket.cmp(&other.bucket))
    }
}

impl Hash for PackCoord {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.workspace_id.hash(state);
        self.bucket.hash(state);
    }
}

impl PackCoord {
    fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.workspace_id.len()
            + self
                .workspace_root
                .as_ref()
                .map_or(0, |root| root.as_os_str().len())
    }
}

struct PackFlight {
    done: Mutex<bool>,
    ready: Condvar,
}

impl PackFlight {
    const fn new() -> Self {
        Self {
            done: Mutex::new(false),
            ready: Condvar::new(),
        }
    }
}

struct FlightLeader<'a> {
    in_flight: &'a Mutex<HashMap<PackCoord, Arc<PackFlight>, FixedState>>,
    coord: PackCoord,
    flight: Arc<PackFlight>,
}

impl Drop for FlightLeader<'_> {
    fn drop(&mut self) {
        self.in_flight.lock().remove(&self.coord);
        let mut done = self.flight.done.lock();
        *done = true;
        self.flight.ready.notify_all();
    }
}

/// Number of independent lock stripes for [`LocalIndexStore::dirty`].
const DIRTY_SHARDS: usize = 32;

/// Unique per-store identifier for thread-local [`LAST_DIR_COORD`] entries so
/// a freshly constructed store at a reused stack address never hits a stale
/// thread-local coordinate.
static NEXT_STORE_ID: AtomicU64 = AtomicU64::new(1);

struct ThreadDirCoord {
    store_id: u64,
    epoch: u64,
    scope: u64,
    mem_epoch: u64,
    dir: PathBuf,
    coord: PackCoord,
}

thread_local! {
    static LAST_DIR_COORD: RefCell<Option<ThreadDirCoord>> = const { RefCell::new(None) };
}

type DirtyPackMap = BTreeMap<PathBuf, BTreeMap<String, PersistedFileIndex>>;

#[derive(Clone, Debug)]
struct CachedDirCoord {
    coord: PackCoord,
    proof: Proof,
}

impl CachedDirCoord {
    fn heap_bytes(&self) -> usize {
        self.coord.heap_bytes() + self.proof.weight()
    }
}

/// Persistent subtree `.pack` store rooted at `cache/local-index`.
pub struct LocalIndexStore {
    store_id: u64,
    coord_epoch: AtomicU64,
    root: PathBuf,
    initial_cache_epoch: u64,
    origin: Instant,
    write_backoff_until_ns: AtomicU64,
    dir_coords: Memo<PathBuf, CachedDirCoord>,
    hydrated_packs: Memo<PackCoord, ()>,
    in_flight: Mutex<HashMap<PackCoord, Arc<PackFlight>, FixedState>>,
    dirty_hasher: FixedState,
    dirty: [Mutex<HashMap<PackCoord, DirtyPackMap, FixedState>>; DIRTY_SHARDS],
    /// The `.pack` bytes the index may hold: a flush past it evicts the
    /// oldest packs at once ([`Self::hold_budget`]), not only the daily sweep.
    max_bytes: u64,
    /// The `.pack` bytes under `root` as this process counts them: `None`
    /// until its first write scans them. Never held across filesystem I/O.
    pack_bytes: Mutex<Option<u64>>,
    /// Serializes budget scans and pack evictions without blocking `pack_bytes`
    /// fast-path updates.
    evict_lock: Mutex<()>,
    #[cfg(test)]
    pack_disk_reads: AtomicUsize,
    #[cfg(test)]
    pack_disk_writes: AtomicUsize,
    #[cfg(test)]
    proof_checks: AtomicUsize,
}

impl std::fmt::Debug for LocalIndexStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalIndexStore")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl LocalIndexStore {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self::with_max_bytes(root, Self::default_max_bytes())
    }

    /// [`Self::new`] holding at most `max_bytes` of `.pack` shards.
    #[must_use]
    pub fn with_max_bytes(root: PathBuf, max_bytes: u64) -> Self {
        let initial_cache_epoch = root.parent().map_or(0, |cache_dir| {
            read_cache_epoch_at(&cache_dir.join(CACHE_EPOCH_FILE))
        });
        Self {
            store_id: NEXT_STORE_ID.fetch_add(1, Ordering::Relaxed),
            coord_epoch: AtomicU64::new(1),
            root,
            initial_cache_epoch,
            origin: Instant::now(),
            write_backoff_until_ns: AtomicU64::new(0),
            dir_coords: Memo::new(&octocode_engine::memory::MEMORY).reusable(),
            hydrated_packs: Memo::with_cost_tier(&octocode_engine::memory::MEMORY, CostTier::Scan)
                .reusable(),
            in_flight: Mutex::new(HashMap::with_hasher(FixedState::default())),
            dirty_hasher: FixedState::with_seed(0x517c_c1b7_2722_0a95),
            dirty: std::array::from_fn(|_| Mutex::new(HashMap::with_hasher(FixedState::default()))),
            max_bytes,
            pack_bytes: Mutex::new(None),
            evict_lock: Mutex::new(()),
            #[cfg(test)]
            pack_disk_reads: AtomicUsize::new(0),
            #[cfg(test)]
            pack_disk_writes: AtomicUsize::new(0),
            #[cfg(test)]
            proof_checks: AtomicUsize::new(0),
        }
    }

    /// Monotonic `.cache-epoch` observed when this store was constructed.
    #[must_use]
    pub const fn initial_cache_epoch(&self) -> u64 {
        self.initial_cache_epoch
    }

    /// Default byte budget: [`super::Directory::LocalIndex`]'s share of
    /// [`super::TOTAL_DISK_BYTES`], clamped between `1 MiB` and `128 MiB`.
    #[must_use]
    pub fn default_max_bytes() -> u64 {
        super::Directory::LocalIndex
            .budget()
            .disk_bytes
            .clamp(LOCAL_INDEX_MIN_BYTES_FLOOR, LOCAL_INDEX_MAX_BYTES_CEILING)
    }

    /// Default `.pack` idle TTL (`7 days`).
    #[must_use]
    pub const fn default_max_age() -> Duration {
        match super::UNUSED_ANSWER_RETENTION {
            super::CacheClass::Idle { ttl } | super::CacheClass::Volatile { ttl } => ttl,
            super::CacheClass::Immutable => super::CONTINUATION_IDLE,
        }
    }

    /// Prune stale staging files, expired `.pack` shards, missing workspaces or
    /// deleted indexed files, and enforce `max_bytes` oldest-`mtime`-first.
    pub fn prune(&self, max_bytes: u64, max_age: Duration, now: SystemTime) {
        if prune_index_dir(&self.root, max_bytes, max_age, now) {
            self.hydrated_packs.clear();
            self.coord_epoch.fetch_add(1, Ordering::Release);
        }
    }

    /// Prune `cache/local-index` if present without creating any directories.
    pub fn prune_home(home: &Path, max_bytes: u64, max_age: Duration, now: SystemTime) {
        let root = super::Directory::LocalIndex.path(home);
        if root.is_dir() {
            let _ = prune_index_dir(&root, max_bytes, max_age, now);
        }
    }

    pub fn reset(&self) {
        self.dir_coords.clear();
        self.hydrated_packs.clear();
        for shard in &self.dirty {
            shard.lock().clear();
        }
        self.coord_epoch.fetch_add(1, Ordering::Release);
        self.write_backoff_until_ns.store(0, Ordering::Release);
    }

    fn dirty_shard(
        &self,
        coord: &PackCoord,
    ) -> &Mutex<HashMap<PackCoord, DirtyPackMap, FixedState>> {
        let idx = usize::try_from(self.dirty_hasher.hash_one(coord) & ((DIRTY_SHARDS as u64) - 1))
            .unwrap_or(0);
        &self.dirty[idx]
    }

    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn has_cached_dir(&self, parent_dir: &Path) -> bool {
        self.dir_coords.get(parent_dir).is_some()
    }

    fn elapsed_ns(&self, now: Instant) -> u64 {
        let nanos = now.saturating_duration_since(self.origin).as_nanos();
        u64::try_from(nanos).unwrap_or(u64::MAX).max(1)
    }

    fn is_circuit_open_at(&self, now: Instant) -> bool {
        let until = self.write_backoff_until_ns.load(Ordering::Acquire);
        until != 0 && self.elapsed_ns(now) < until
    }

    fn note_write_error(&self, err: &std::io::Error, now: Instant) {
        if is_write_circuit_error(err) {
            let until = now
                .saturating_duration_since(self.origin)
                .saturating_add(WRITE_BACKOFF)
                .as_nanos();
            let clamped = u64::try_from(until).unwrap_or(u64::MAX).max(1);
            self.write_backoff_until_ns
                .store(clamped, Ordering::Release);
        }
    }

    fn coord_for_dir(&self, parent_dir: &Path) -> PackCoord {
        let scope = octocode_engine::search::trigram_index::current_coord_scope();
        let use_thread_cache = scope != 0 && !octocode_io::memo::is_cache_bypassed();
        let epoch = self.coord_epoch.load(Ordering::Acquire);
        let mem_epoch = octocode_engine::memory::MEMORY.clear_epoch();
        if use_thread_cache {
            let thread_hit = LAST_DIR_COORD.with(|cell| {
                let slot = cell.borrow();
                slot.as_ref().and_then(|entry| {
                    (entry.store_id == self.store_id
                        && entry.epoch == epoch
                        && entry.scope == scope
                        && entry.mem_epoch == mem_epoch
                        && entry.dir == parent_dir)
                        .then(|| entry.coord.clone())
                })
            });
            if let Some(coord) = thread_hit {
                return coord;
            }
        }

        let coord = if let Some(hit) = self.dir_coords.get(parent_dir)
            && {
                #[cfg(test)]
                self.proof_checks.fetch_add(1, Ordering::Relaxed);
                hit.value.proof.holds()
            } {
            hit.value.coord.clone()
        } else {
            let cached = compute_pack_coord_with_proof(parent_dir);
            let coord = cached.coord.clone();
            let weight = size_of::<PathBuf>() + parent_dir.as_os_str().len() + cached.heap_bytes();
            let _ = self.dir_coords.insert(
                parent_dir.to_path_buf(),
                cached,
                weight,
                Some(octocode_engine::memory::IDLE),
            );
            coord
        };
        if use_thread_cache && coord.workspace_root.is_some() {
            LAST_DIR_COORD.with(|cell| {
                let mut slot = cell.borrow_mut();
                match slot.as_mut() {
                    Some(entry) => {
                        entry.store_id = self.store_id;
                        entry.epoch = epoch;
                        entry.scope = scope;
                        entry.mem_epoch = mem_epoch;
                        entry.dir.clear();
                        entry.dir.push(parent_dir);
                        entry.coord = coord.clone();
                    }
                    None => {
                        *slot = Some(ThreadDirCoord {
                            store_id: self.store_id,
                            epoch,
                            scope,
                            mem_epoch,
                            dir: parent_dir.to_path_buf(),
                            coord: coord.clone(),
                        });
                    }
                }
            });
        }
        coord
    }

    fn pack_path(&self, coord: &PackCoord) -> PathBuf {
        self.root
            .join(&*coord.workspace_id)
            .join(format!("{:02x}.pack", coord.bucket))
    }

    fn lock_path(&self, coord: &PackCoord) -> PathBuf {
        self.root
            .join(&*coord.workspace_id)
            .join(format!("{:02x}.pack.lock", coord.bucket))
    }

    fn mark_pack_hydrated(&self, coord: &PackCoord) {
        let _ = self.hydrated_packs.insert(
            coord.clone(),
            (),
            coord.heap_bytes(),
            Some(octocode_engine::memory::IDLE),
        );
    }

    fn evict_hydrated_paths(&self, evicted_paths: &[PathBuf]) {
        for path in evicted_paths {
            if let Some(coord) = pack_coord_from_path(path) {
                self.hydrated_packs.remove(&coord);
            }
        }
    }

    fn requeue_dirty(&self, coord: PackCoord, updates: DirtyPackMap) {
        let mut dirty = self.dirty_shard(&coord).lock();
        let target_pack = dirty.entry(coord).or_default();
        for (dir_path, entries) in updates {
            let target_dir = target_pack.entry(dir_path).or_default();
            for (name, entry) in entries {
                match target_dir.get_mut(&name) {
                    Some(newer) if newer.stamp == entry.stamp => {
                        newer.judged_masked = newer.judged_masked.or(entry.judged_masked);
                        newer.line_count = newer.line_count.or(entry.line_count);
                        newer.sha256 = newer.sha256.or(entry.sha256);
                    }
                    Some(_) => {
                        // A newer write arrived for this file while we waited
                        // for the pack lock; keep the newer record.
                    }
                    None => {
                        target_dir.insert(name, entry);
                    }
                }
            }
        }
    }

    fn load_pack_single_flight(&self, coord: &PackCoord) {
        if self.hydrated_packs.get(coord).is_some() {
            return;
        }
        let leader = {
            let mut in_flight = self.in_flight.lock();
            if self.hydrated_packs.get(coord).is_some() {
                return;
            }
            if let Some(existing) = in_flight.get(coord).cloned() {
                drop(in_flight);
                let mut done = existing.done.lock();
                while !*done {
                    if octocode_engine::deep_stack::caller_stopped() {
                        return;
                    }
                    let _ = existing
                        .ready
                        .wait_for(&mut done, super::disk::CANCEL_SLICE);
                }
                return;
            }
            let flight = Arc::new(PackFlight::new());
            in_flight.insert(coord.clone(), Arc::clone(&flight));
            FlightLeader {
                in_flight: &self.in_flight,
                coord: coord.clone(),
                flight,
            }
        };

        let pack_path = self.pack_path(coord);
        match read_file_limited(&pack_path, PACK_READ_LIMIT_BYTES) {
            Ok(Some(bytes)) => {
                #[cfg(test)]
                self.pack_disk_reads.fetch_add(1, Ordering::Relaxed);
                // `hydrate_subtree_pack` validates magic, version, CRC32, and
                // bounds in one pass via `PackView::parse` (no double CRC32).
                if !hydrate_subtree_pack(&bytes) {
                    let _ = std::fs::remove_file(&pack_path);
                }
                self.mark_pack_hydrated(coord);
            }
            Ok(None) => {
                #[cfg(test)]
                self.pack_disk_reads.fetch_add(1, Ordering::Relaxed);
                let _ = std::fs::remove_file(&pack_path);
                self.mark_pack_hydrated(coord);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.mark_pack_hydrated(coord);
            }
            Err(_) => {
                // Transient I/O error (e.g. EMFILE): do not poison the pack as
                // hydrated so a later lookup can retry once the error clears.
            }
        }
        drop(leader);
    }

    fn flush_one_pack(&self, coord: &PackCoord, updates: DirtyPackMap, now: Instant) {
        if self.is_circuit_open_at(now) {
            return;
        }
        #[cfg(test)]
        self.pack_disk_writes.fetch_add(1, Ordering::Relaxed);

        let ws_dir = self.root.join(&*coord.workspace_id);
        if let Err(err) = create_private_dir_all(&ws_dir) {
            self.note_write_error(&err, now);
            return;
        }
        if let Some(ws_root) = &coord.workspace_root
            && let Some(ws_str) = ws_root.to_str()
        {
            let root_marker = ws_dir.join(ROOT_MARKER);
            if !root_marker.is_file()
                && let Err(err) = write_atomic(&root_marker, ws_str.as_bytes(), false)
            {
                self.note_write_error(&err, now);
                return;
            }
        }
        let lock_path = self.lock_path(coord);
        let _guard = match lock_path_within(&lock_path, REUSE_LOCK_WAIT, LOCK_POLL) {
            Ok(guard) => guard,
            Err(LockError::Io(err)) => {
                self.note_write_error(&err, now);
                return;
            }
            Err(LockError::Busy) => {
                // Re-queue drained dirty entries so a busy lock never silently
                // discards freshly indexed metadata.
                self.requeue_dirty(coord.clone(), updates);
                return;
            }
        };

        let pack_path = self.pack_path(coord);
        let existing_bytes = match read_existing_pack_bytes(&pack_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.note_write_error(&err, now);
                return;
            }
        };
        let existing_view = existing_bytes.as_deref().and_then(|bytes| {
            let parsed = PackView::parse(bytes);
            if parsed.is_none() {
                let _ = std::fs::remove_file(&pack_path);
            }
            parsed
        });

        let Some(encoded) = encode_merged_subtree_pack(existing_view.as_ref(), &updates) else {
            return;
        };
        let old_len = existing_bytes.as_ref().map_or_else(
            || std::fs::symlink_metadata(&pack_path).map_or(0, |meta| meta.len()),
            |bytes| octocode_engine::num::saturating_u64(bytes.len()),
        );
        if let Err(err) = write_atomic(&pack_path, &encoded, false) {
            self.note_write_error(&err, now);
            return;
        }
        self.hold_budget(
            &pack_path,
            old_len,
            octocode_engine::num::saturating_u64(encoded.len()),
        );
    }

    /// Count a pack write of `new_len` bytes over `old_len` at `written`, and
    /// when the index is then past [`Self::max_bytes`], evict the oldest
    /// packs (never `written`) outside the `pack_bytes` lock and selectively
    /// remove only evicted packs from `hydrated_packs`.
    fn hold_budget(&self, written: &Path, old_len: u64, new_len: u64) {
        let needs_scan_or_evict = {
            let mut counted = self.pack_bytes.lock();
            match *counted {
                Some(total) => {
                    let next = total.saturating_sub(old_len).saturating_add(new_len);
                    if next <= self.max_bytes {
                        *counted = Some(next);
                        false
                    } else {
                        true
                    }
                }
                None => true,
            }
        };
        if !needs_scan_or_evict {
            return;
        }
        let _evict_guard = self.evict_lock.lock();
        let total = packs_under(&self.root)
            .iter()
            .map(|pack| pack.bytes)
            .fold(0u64, u64::saturating_add);
        let final_total = if total > self.max_bytes {
            let (left, evicted_paths) = evict_oldest_packs(&self.root, self.max_bytes, written);
            if !evicted_paths.is_empty() {
                self.evict_hydrated_paths(&evicted_paths);
            }
            left
        } else {
            total
        };
        *self.pack_bytes.lock() = Some(final_total);
    }

    fn flush_at(&self, now: Instant) {
        self.coord_epoch.fetch_add(1, Ordering::Release);
        let mut batches: Vec<(PackCoord, DirtyPackMap)> = Vec::new();
        for shard in &self.dirty {
            let mut dirty = shard.lock();
            if !dirty.is_empty() {
                batches.extend(dirty.drain());
            }
        }
        if batches.is_empty() || self.is_circuit_open_at(now) {
            return;
        }
        let workers = octocode_engine::cpu::host()
            .share()
            .min(batches.len())
            .max(1);
        if workers <= 1 || batches.len() <= 1 {
            for (coord, updates) in batches {
                self.flush_one_pack(&coord, updates, now);
            }
            return;
        }
        let batch_slots: Vec<Mutex<Option<(PackCoord, DirtyPackMap)>>> = batches
            .into_iter()
            .map(|item| Mutex::new(Some(item)))
            .collect();
        let next = AtomicUsize::new(0);
        let _ = octocode_engine::cpu::run_parallel(workers, |_worker_id| {
            loop {
                let idx = next.fetch_add(1, Ordering::Relaxed);
                let Some(slot) = batch_slots.get(idx) else {
                    break;
                };
                if let Some((coord, updates)) = slot.lock().take() {
                    self.flush_one_pack(&coord, updates, now);
                }
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn pack_disk_reads(&self) -> usize {
        self.pack_disk_reads.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn pack_disk_writes(&self) -> usize {
        self.pack_disk_writes.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn proof_checks(&self) -> usize {
        self.proof_checks.load(Ordering::Relaxed)
    }
}

impl IndexPersistence for LocalIndexStore {
    fn store_id(&self) -> u64 {
        self.store_id
    }

    fn ensure_directory_loaded(&self, parent_dir: &Path) {
        let coord = self.coord_for_dir(parent_dir);
        self.load_pack_single_flight(&coord);
    }

    fn record_file(&self, path: &Path, entry: PersistedFileIndex) {
        let Some(parent) = path.parent() else {
            return;
        };
        if !shown_as_is(&parent.join(&entry.file_name)) {
            return;
        }
        let coord = self.coord_for_dir(parent);
        let mut dirty = self.dirty_shard(&coord).lock();
        let dir_map = dirty
            .entry(coord)
            .or_default()
            .entry(parent.to_path_buf())
            .or_default();
        match dir_map.get_mut(&entry.file_name) {
            Some(existing) if existing.stamp == entry.stamp => {
                existing.ascii_only = entry.ascii_only;
                existing.judged_masked = entry.judged_masked.or(existing.judged_masked);
                existing.line_count = entry.line_count.or(existing.line_count);
                existing.sha256 = entry.sha256.or(existing.sha256);
                existing.filter = entry.filter;
            }
            _ => {
                dir_map.insert(entry.file_name.clone(), entry);
            }
        }
    }

    fn flush(&self) {
        self.flush_at(Instant::now());
    }

    /// Judged as a whole read of `path` judges its source
    /// ([`crate::security::JudgedText::judge`]): bytes past the size a read
    /// judges whole are not judged here, so they stay in memory.
    fn serves_unchanged(&self, path: &Path, bytes: &[u8]) -> bool {
        let security = crate::security::ContentSecurity::new();
        bytes.len() as u64 <= security.limits().whole_source_bytes()
            && crate::security::searched_text(bytes, |text| {
                Some(crate::security::JudgedText::judge(text, path, &security))
            })
            .is_none()
    }
}

/// Whether a reply shows `path` as it is, so the index may name it on disk.
/// A pack names an entry by its directory and file name and `.root` by its
/// workspace root, each a part of `path`; a path the redactor rewrites (a
/// file, directory or workspace root named after a credential) is held in
/// this process's trigram memo alone, as a held saved response is, and a
/// later process indexes it again on its first read. A path with no UTF-8
/// form has no persisted form ([`encode_subtree_pack`] skips it).
fn shown_as_is(path: &Path) -> bool {
    path.to_str().is_some_and(|text| {
        crate::security::ContentSecurity::new()
            .sanitize_leaf(text)
            .is_none()
    })
}

fn read_existing_pack_bytes(pack_path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match read_file_limited(pack_path, PACK_READ_LIMIT_BYTES) {
        Ok(Some(bytes)) => Ok(Some(bytes)),
        Ok(None) => {
            let _ = std::fs::remove_file(pack_path);
            Ok(None)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn is_write_circuit_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::ReadOnlyFilesystem
            | std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::StorageFull
    )
}

fn find_workspace_root_with_proof(dir: &Path) -> (Option<&Path>, Proof) {
    let mut proof = Proof::default();
    for anc in dir.ancestors() {
        for marker in WORKSPACE_MARKERS {
            let candidate = anc.join(marker);
            let present = std::fs::symlink_metadata(&candidate).is_ok();
            proof.record_presence(candidate, present);
            if present {
                return (Some(anc), proof);
            }
        }
    }
    (None, proof)
}

fn pack_coord_from_path(pack_path: &Path) -> Option<PackCoord> {
    let stem = pack_path.file_stem()?.to_str()?;
    let bucket = u8::from_str_radix(stem, 16).ok()?;
    let workspace_id = pack_path.parent()?.file_name()?.to_str()?;
    Some(PackCoord {
        workspace_id: Arc::from(workspace_id),
        workspace_root: None,
        bucket,
    })
}

fn workspace_id_of(workspace_root: &Path) -> Arc<str> {
    let raw = workspace_root.as_os_str().as_encoded_bytes();
    let hex = sha256(raw);
    let prefix = hex.get(..16).unwrap_or(&hex);
    let mut crc = Crc32Hasher::new();
    crc.update(raw);
    Arc::from(format!("{prefix}{:08x}", crc.finalize()))
}

fn compute_pack_coord_with_proof(parent_dir: &Path) -> CachedDirCoord {
    let hasher = FixedState::with_seed(0x4F43_544F_5041_434B);
    let (ws_root, proof) = find_workspace_root_with_proof(parent_dir);
    let coord = if let Some(ws_root) = ws_root {
        let workspace_id = workspace_id_of(ws_root);
        let rel = parent_dir.strip_prefix(ws_root).unwrap_or(Path::new(""));
        let top = rel.components().find_map(|comp| match comp {
            Component::Normal(name) => Some(name.as_encoded_bytes()),
            _ => None,
        });
        let bucket = match top {
            None => 0,
            Some(bytes) => {
                let h = hasher.hash_one(bytes);
                let span = u64::from(WORKSPACE_PACK_BUCKETS - 1);
                u8::try_from((h % span) + 1).unwrap_or(1)
            }
        };
        PackCoord {
            workspace_id,
            workspace_root: Some(Arc::from(ws_root)),
            bucket,
        }
    } else {
        let raw = parent_dir.as_os_str().as_encoded_bytes();
        let h = hasher.hash_one(raw);
        let bucket = u8::try_from(h % u64::from(WORKSPACE_PACK_BUCKETS)).unwrap_or(0);
        PackCoord {
            workspace_id: Arc::from("unrooted"),
            workspace_root: None,
            bucket,
        }
    };
    CachedDirCoord { coord, proof }
}

struct SurvivingPack {
    modified: SystemTime,
    bytes: u64,
    path: PathBuf,
    ws_dir: PathBuf,
}

enum PackInspection {
    Removed,
    Unchanged(u64),
    Compacted(u64),
}

fn try_lock_existing_or_create(lock_path: &Path) -> Option<LockedFile> {
    lock_path_within(lock_path, Duration::ZERO, Duration::ZERO).ok()
}

fn remove_unlocked_lock_file(lock_path: &Path) {
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
    else {
        return;
    };
    if let Ok(guard) = lock_within(file, Duration::ZERO, Duration::ZERO)
        && guard.still_at(lock_path)
    {
        #[cfg(not(unix))]
        drop(guard);
        let _ = std::fs::remove_file(lock_path);
        #[cfg(unix)]
        drop(guard);
    }
}

fn remove_unlocked_pack_lock(pack_path: &Path) {
    remove_unlocked_lock_file(&pack_path.with_extension("pack.lock"));
}

fn inspect_or_compact_pack(
    pack_path: &Path,
    pack_mtime: SystemTime,
    current_len: u64,
) -> PackInspection {
    match read_file_limited(pack_path, PACK_READ_LIMIT_BYTES) {
        Ok(None) => {
            let _ = std::fs::remove_file(pack_path);
            PackInspection::Removed
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => PackInspection::Removed,
        Err(_) => PackInspection::Unchanged(current_len),
        Ok(Some(bytes)) => {
            let Some(view) = PackView::parse(&bytes) else {
                let _ = std::fs::remove_file(pack_path);
                return PackInspection::Removed;
            };
            let dir_count = view.dirs().len();
            let mut dir_live = Vec::with_capacity(dir_count);
            for idx in 0..dir_count {
                let live = u32::try_from(idx)
                    .ok()
                    .and_then(|dir_idx| view.dir_path(dir_idx))
                    .is_some_and(|dir_str| Path::new(dir_str).is_dir());
                dir_live.push(live);
            }
            let lock_path = pack_path.with_extension("pack.lock");
            if !dir_live.iter().any(|&live| live) {
                let Some(_guard) = try_lock_existing_or_create(&lock_path) else {
                    return PackInspection::Unchanged(current_len);
                };
                let _ = std::fs::remove_file(pack_path);
                return PackInspection::Removed;
            }

            let mut any_missing = dir_live.iter().any(|&live| !live);
            if !any_missing {
                for rec in view.entries() {
                    let exists = view
                        .dir_path(rec.dir_index.get())
                        .zip(view.entry_name(rec))
                        .is_some_and(|(dir_str, name_str)| {
                            std::fs::symlink_metadata(Path::new(dir_str).join(name_str)).is_ok()
                        });
                    if !exists {
                        any_missing = true;
                        break;
                    }
                }
            }
            if !any_missing {
                return PackInspection::Unchanged(current_len);
            }

            let Some(_guard) = try_lock_existing_or_create(&lock_path) else {
                return PackInspection::Unchanged(current_len);
            };
            let mut groups_by_dir: BTreeMap<PathBuf, Vec<PersistedFileIndex>> = BTreeMap::new();
            for rec in view.entries() {
                let dir_idx_u32 = rec.dir_index.get();
                let Ok(dir_idx) = usize::try_from(dir_idx_u32) else {
                    continue;
                };
                if !dir_live.get(dir_idx).copied().unwrap_or(false) {
                    continue;
                }
                let (Some(dir_str), Some(name_str)) =
                    (view.dir_path(dir_idx_u32), view.entry_name(rec))
                else {
                    continue;
                };
                let dir_path = Path::new(dir_str);
                if std::fs::symlink_metadata(dir_path.join(name_str)).is_err() {
                    continue;
                }
                if let Some(item) = view.materialize_persisted_entry(rec) {
                    groups_by_dir
                        .entry(dir_path.to_path_buf())
                        .or_default()
                        .push(item);
                }
            }
            if groups_by_dir.is_empty() {
                let _ = std::fs::remove_file(pack_path);
                return PackInspection::Removed;
            }
            let groups: Vec<SubtreeDirEntries> = groups_by_dir
                .into_iter()
                .map(|(dir, entries)| SubtreeDirEntries { dir, entries })
                .collect();
            let Some(encoded) = encode_subtree_pack(&groups) else {
                return PackInspection::Unchanged(current_len);
            };
            if write_atomic(pack_path, &encoded, false).is_err() {
                return PackInspection::Unchanged(current_len);
            }
            if let Ok(file) = std::fs::File::open(pack_path) {
                let _ = file.set_times(std::fs::FileTimes::new().set_modified(pack_mtime));
            }
            PackInspection::Compacted(u64::try_from(encoded.len()).unwrap_or(u64::MAX))
        }
    }
}

/// The `.pack` shards under `index_root`, each with its workspace directory.
fn packs_under(index_root: &Path) -> Vec<SurvivingPack> {
    let mut packs = Vec::new();
    for workspace in std::fs::read_dir(index_root)
        .into_iter()
        .flatten()
        .flatten()
    {
        let ws_dir = workspace.path();
        for child in std::fs::read_dir(&ws_dir).into_iter().flatten().flatten() {
            let path = child.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("pack") {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_file() {
                packs.push(SurvivingPack {
                    modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    bytes: meta.len(),
                    path,
                    ws_dir: ws_dir.clone(),
                });
            }
        }
    }
    packs
}

/// Remove the oldest `.pack` shards under `index_root` (each under its own
/// lock, as the sweep does; one in use stays) until their bytes are within
/// `max_bytes`, never `keep`. Returns the bytes left and the paths removed.
fn evict_oldest_packs(index_root: &Path, max_bytes: u64, keep: &Path) -> (u64, Vec<PathBuf>) {
    let mut packs = packs_under(index_root);
    let mut total = packs
        .iter()
        .map(|pack| pack.bytes)
        .fold(0u64, u64::saturating_add);
    packs.sort_unstable_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    let mut evicted = Vec::new();
    for pack in &packs {
        if total <= max_bytes {
            break;
        }
        if pack.path == keep {
            continue;
        }
        let lock_path = pack.path.with_extension("pack.lock");
        let Some(guard) = try_lock_existing_or_create(&lock_path) else {
            continue;
        };
        match std::fs::remove_file(&pack.path) {
            Ok(()) => {
                total = total.saturating_sub(pack.bytes);
                evicted.push(pack.path.clone());
                drop(guard);
                remove_unlocked_pack_lock(&pack.path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                total = total.saturating_sub(pack.bytes);
            }
            Err(_) => {}
        }
    }
    (total, evicted)
}

fn prune_index_dir(index_root: &Path, max_bytes: u64, max_age: Duration, now: SystemTime) -> bool {
    let Ok(entries) = std::fs::read_dir(index_root) else {
        return false;
    };
    let staging_ttl = super::CONTINUATION_IDLE;
    let mut changed = false;
    let mut surviving: Vec<SurvivingPack> = Vec::new();
    let mut candidate_ws_dirs: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            if path.extension().and_then(|ext| ext.to_str()) == Some("tmp")
                && std::fs::symlink_metadata(&path)
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age > staging_ttl)
                && std::fs::remove_file(&path).is_ok()
            {
                changed = true;
            }
            continue;
        }

        let ws_dir = path;
        let root_marker = ws_dir.join(ROOT_MARKER);
        if let Ok(Some(raw_root)) = read_file_limited(&root_marker, 16 * 1024)
            && let Ok(root_str) = simdutf8::basic::from_utf8(&raw_root)
        {
            let trimmed = root_str.trim();
            if !trimmed.is_empty() && !Path::new(trimmed).is_dir() {
                if std::fs::remove_dir_all(&ws_dir).is_ok() {
                    changed = true;
                }
                continue;
            }
        }

        let Ok(ws_entries) = std::fs::read_dir(&ws_dir) else {
            continue;
        };
        let mut has_fresh_staging = false;
        let mut fresh_staging_packs: HashSet<PathBuf, FixedState> =
            HashSet::with_hasher(FixedState::default());
        let mut lock_files: Vec<PathBuf> = Vec::new();

        for child in ws_entries.flatten() {
            let child_path = child.path();
            let ext = child_path.extension().and_then(|s| s.to_str());
            let Ok(meta) = std::fs::symlink_metadata(&child_path) else {
                continue;
            };
            let modified = meta.modified().ok();
            match ext {
                Some("tmp") => {
                    if modified
                        .and_then(|m| now.duration_since(m).ok())
                        .is_some_and(|age| age > staging_ttl)
                    {
                        if std::fs::remove_file(&child_path).is_ok() {
                            changed = true;
                        }
                    } else {
                        has_fresh_staging = true;
                        if let Some(name) = child_path.file_name().and_then(|s| s.to_str()) {
                            let trimmed = name.strip_prefix('.').unwrap_or(name);
                            if let Some((prefix, _)) = trimmed
                                .split_once(".pack-")
                                .or_else(|| trimmed.split_once(".pack."))
                            {
                                fresh_staging_packs
                                    .insert(child_path.with_file_name(format!("{prefix}.pack")));
                            }
                        }
                    }
                }
                Some("lock") => {
                    lock_files.push(child_path);
                }
                Some("pack") => {
                    if !meta.is_file() {
                        if std::fs::remove_file(&child_path).is_ok() {
                            changed = true;
                        }
                        continue;
                    }
                    let pack_mtime = modified.unwrap_or(now);
                    if now
                        .duration_since(pack_mtime)
                        .is_ok_and(|age| age > max_age)
                    {
                        let lock_path = child_path.with_extension("pack.lock");
                        if let Some(guard) = try_lock_existing_or_create(&lock_path) {
                            if std::fs::remove_file(&child_path).is_ok() {
                                changed = true;
                                drop(guard);
                                remove_unlocked_pack_lock(&child_path);
                            }
                        } else {
                            surviving.push(SurvivingPack {
                                modified: pack_mtime,
                                bytes: meta.len(),
                                path: child_path,
                                ws_dir: ws_dir.clone(),
                            });
                        }
                        continue;
                    }
                    match inspect_or_compact_pack(&child_path, pack_mtime, meta.len()) {
                        PackInspection::Removed => {
                            changed = true;
                            remove_unlocked_pack_lock(&child_path);
                        }
                        PackInspection::Compacted(new_len) => {
                            changed = true;
                            surviving.push(SurvivingPack {
                                modified: pack_mtime,
                                bytes: new_len,
                                path: child_path,
                                ws_dir: ws_dir.clone(),
                            });
                        }
                        PackInspection::Unchanged(len) => {
                            surviving.push(SurvivingPack {
                                modified: pack_mtime,
                                bytes: len,
                                path: child_path,
                                ws_dir: ws_dir.clone(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }

        for lock_path in lock_files {
            let companion_pack = lock_path.with_extension("");
            if !companion_pack.exists() && !fresh_staging_packs.contains(&companion_pack) {
                remove_unlocked_lock_file(&lock_path);
            }
        }
        if !has_fresh_staging {
            candidate_ws_dirs.push(ws_dir);
        }
    }

    let mut total_bytes = surviving
        .iter()
        .map(|pack| pack.bytes)
        .fold(0u64, u64::saturating_add);
    let mut retained_ws: HashSet<PathBuf, FixedState> = HashSet::with_hasher(FixedState::default());

    if total_bytes > max_bytes {
        surviving.sort_unstable_by(|a, b| {
            a.modified
                .cmp(&b.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        for pack in &surviving {
            if total_bytes > max_bytes {
                let lock_path = pack.path.with_extension("pack.lock");
                let Some(guard) = try_lock_existing_or_create(&lock_path) else {
                    retained_ws.insert(pack.ws_dir.clone());
                    continue;
                };
                match std::fs::remove_file(&pack.path) {
                    Ok(()) => {
                        total_bytes = total_bytes.saturating_sub(pack.bytes);
                        changed = true;
                        drop(guard);
                        remove_unlocked_pack_lock(&pack.path);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        total_bytes = total_bytes.saturating_sub(pack.bytes);
                        drop(guard);
                    }
                    Err(_) => {
                        drop(guard);
                        retained_ws.insert(pack.ws_dir.clone());
                    }
                }
            } else {
                retained_ws.insert(pack.ws_dir.clone());
            }
        }
    } else {
        for pack in &surviving {
            retained_ws.insert(pack.ws_dir.clone());
        }
    }

    for ws_dir in candidate_ws_dirs {
        if !retained_ws.contains(&ws_dir) {
            let _ = std::fs::remove_file(ws_dir.join(ROOT_MARKER));
            if let Ok(rem) = std::fs::read_dir(&ws_dir) {
                for item in rem.flatten() {
                    let p = item.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("lock") {
                        remove_unlocked_lock_file(&p);
                    }
                }
            }
            if std::fs::remove_dir(&ws_dir).is_ok() {
                changed = true;
            }
        }
    }

    changed
}

#[cfg(test)]
mod tests;
