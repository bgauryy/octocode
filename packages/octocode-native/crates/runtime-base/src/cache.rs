//! Retained continuation state with a bounded 3-tier L1 memory layer
//! ([`TierPolicy`]) in front of persistent `.entry` files, or process memory
//! alone for memory-only sessions.
//! Fresh tool requests never use this store to reuse computed results; its
//! only fresh-request reader is `octocode_providers::saved_answers`, whose
//! provider answers are revalidated or reused as their origin states. The
//! in-memory memos keyed by content digest (`octocode_tools_shared::page_memo`:
//! outlines, parsed declarations, name mentions) are the other results a
//! fresh request may reuse.
pub(crate) mod compressed;
mod disk;
mod entry_budget;
pub mod local_index;
pub mod rows;
pub use compressed::CompressedCodec;
pub use disk::{Disk, NotStored};
pub use entry_budget::cap_entries;
pub use local_index::{
    CACHE_EPOCH_FILE, LocalIndexStore, bump_cache_epoch, cache_epoch_path, read_cache_epoch,
};

use octocode_engine::stamp::SourceStamp;
use octocode_io::memo::{CostTier, Memo};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Issued work remains reachable while pages are being consumed.
pub const CONTINUATION_IDLE: Duration = octocode_engine::memory::IDLE;
pub const CONTINUATION_RETENTION: CacheClass = CacheClass::Idle {
    ttl: CONTINUATION_IDLE,
};

/// Saved answers (provider answers, language-server outlines) unused this long
/// are dropped: a later request reads them again. It bounds how long private
/// bytes sit on disk, on top of each store's byte budget and `cache clear`;
/// it says nothing about freshness.
pub const UNUSED_ANSWER_RETENTION: CacheClass = CacheClass::Idle {
    ttl: Duration::from_secs(7 * 24 * 60 * 60),
};

/// Total disk bytes every persistent store under an Octocode home holds
/// together (`Directory::ALL` plus URL captures): partitioned across the
/// stores so their disk caps sum to this one constant.
pub const TOTAL_DISK_BYTES: u64 = octocode_engine::memory::MAX_MEMORY_BUDGET as u64;
const TOTAL_BUDGET_SHARES: u64 = 64;
const URL_CAPTURE_SHARES: u64 = 2;
/// Persistent store directories: construction and maintenance share this inventory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Directory {
    ResponsePages,
    Continuations,
    SectionAssessments,
    LspAnswers,
    GraphRows,
    ProviderAnswers,
    LspSymbols,
    JudgmentWindows,
    LocalIndex,
    StructuralOutlines,
}
impl Directory {
    pub const ALL: [Self; 10] = [
        Self::ResponsePages,
        Self::Continuations,
        Self::SectionAssessments,
        Self::LspAnswers,
        Self::GraphRows,
        Self::ProviderAnswers,
        Self::LspSymbols,
        Self::JudgmentWindows,
        Self::LocalIndex,
        Self::StructuralOutlines,
    ];

    pub fn path(self, home: &Path) -> PathBuf {
        match self {
            Self::ResponsePages => home.join("tmp/response-pages"),
            Self::Continuations => home.join("tmp/continuations"),
            Self::SectionAssessments => home.join("tmp/section-assessments"),
            Self::LspAnswers => home.join("tmp/lsp-answers"),
            Self::GraphRows => home.join("tmp/graph-rows"),
            // Outlives its session, so not under `tmp`; values framed by [`CompressedCodec`].
            Self::ProviderAnswers => home.join("cache/provider-answers"),
            // Language-server outlines and workspace symbols, kept across
            // restarts (`octocode_tool_lsp::lsp_search::SavedSymbols`); values
            // framed by [`CompressedCodec`].
            Self::LspSymbols => home.join("cache/lsp-symbols"),
            // Learned model context-window bounds keyed by hashed endpoint,
            // model and window class (`octocode_tool_clasify::judgment::windows`);
            // values framed by [`CompressedCodec`].
            Self::JudgmentWindows => home.join("cache/judgment-windows"),
            // Source-free top-level-subtree zerocopy trigram & judgment packfiles.
            Self::LocalIndex => home.join("cache/local-index"),
            // Source-free declaration outlines of unchanged texts: coordinates
            // and kinds only, and relevance word counts of unredacted texts
            // (`octocode_tool_local::local_search::SavedOutlines`).
            Self::StructuralOutlines => home.join("cache/structural-outlines"),
        }
    }

    /// Minimum entry lifetime guaranteed for production entries in this store,
    /// allowing [`Disk::trim`] to skip opening fresh `.entry` headers.
    pub const fn min_ttl(self) -> Option<Duration> {
        match self {
            Self::ResponsePages
            | Self::Continuations
            | Self::SectionAssessments
            | Self::LspAnswers
            | Self::GraphRows => Some(CONTINUATION_IDLE),
            Self::ProviderAnswers
            | Self::LspSymbols
            | Self::JudgmentWindows
            | Self::StructuralOutlines => UNUSED_ANSWER_RETENTION.ttl(),
            Self::LocalIndex => None,
        }
    }

    const fn shares(self) -> u64 {
        match self {
            Self::ProviderAnswers => 18,
            Self::Continuations => 10,
            Self::ResponsePages => 8,
            Self::StructuralOutlines => 6,
            Self::LspSymbols => 6,
            Self::GraphRows => 4,
            Self::LocalIndex => 4,
            Self::LspAnswers => 3,
            Self::SectionAssessments => 2,
            Self::JudgmentWindows => 1,
        }
    }

    /// This directory's share of [`TOTAL_DISK_BYTES`].
    #[must_use]
    pub const fn budget(self) -> CacheConfig {
        CacheConfig {
            disk_bytes: (TOTAL_DISK_BYTES / TOTAL_BUDGET_SHARES) * self.shares(),
        }
    }

    /// The inventory directory a store directory is, by its name.
    fn named(path: &Path) -> Option<Self> {
        let name = path.file_name()?;
        Self::ALL
            .into_iter()
            .find(|directory| directory.path(Path::new("")).file_name() == Some(name))
    }

    /// The tier and TTL floor of a store opened on `path` by [`Store::new`]:
    /// the provider-answer stores and the local index choose their own.
    fn defaults_for_path(path: &Path) -> (TierPolicy, Option<Duration>) {
        match Self::named(path) {
            Some(directory @ Self::SectionAssessments) => {
                (TierPolicy::AuthoritativeDisk, directory.min_ttl())
            }
            Some(
                directory @ (Self::ResponsePages
                | Self::Continuations
                | Self::LspAnswers
                | Self::GraphRows
                | Self::LspSymbols
                | Self::JudgmentWindows
                | Self::StructuralOutlines),
            ) => (TierPolicy::StampValidated, directory.min_ttl()),
            Some(Self::ProviderAnswers | Self::LocalIndex) | None => {
                (TierPolicy::StampValidated, None)
            }
        }
    }
}

/// How a persistent [`Store`] coordinates its in-process L1 [`Memo`] with its
/// on-disk `.entry` files.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TierPolicy {
    /// Immutable content-addressed entries (e.g. `SHA-256` provider bodies):
    /// populated on both write and read under [`CostTier::Expensive`], verified
    /// via `1` `symlink_metadata` stamp check (`0` file opens/reads on warm
    /// hits).
    ContentAddressed,
    /// Mutable or idle-expiring entries: populated on disk read, verified via
    /// `1` `symlink_metadata` check (`size`, `mtime_ns`, `ctime_ns`, `inode`)
    /// so external updates or deletions invalidate L1 while warm hits skip
    /// `open`, `read`, and deserialization.
    StampValidated,
    /// Cross-process read-modify-write state guarded by advisory entry locks
    /// (`SectionAssessments`, `KeptAnswers::references`): bypasses in-process
    /// L1 when backed by disk.
    AuthoritativeDisk,
}

/// An entry's identity. `scope` is opaque to the store: a provider passes
/// its credential `octocode_github::Partition::identity`, a local memo
/// whatever separates its entries (a path, a parser, a files digest).
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CacheKey {
    pub namespace: String,
    pub scope: String,
    pub resource: String,
}

/// How an entry ages; the writer chooses it, with its window, at `put_confirmed`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheClass {
    /// Keyed by a content digest or a commit SHA: never expires and is always
    /// fresh. Only the byte budget evicts it.
    Immutable,
    /// Expires `ttl` after it is stored.
    Volatile { ttl: Duration },
    /// Expires `ttl` after its last use: every read restarts its lifetime in
    /// both tiers, so retained work lives while a reader keeps using it.
    Idle { ttl: Duration },
}

impl CacheClass {
    pub const fn ttl(self) -> Option<Duration> {
        match self {
            Self::Volatile { ttl } | Self::Idle { ttl } => Some(ttl),
            Self::Immutable => None,
        }
    }

    /// The lifetime a read restarts, for a class whose age counts from its
    /// last use.
    fn idle(self) -> Option<Duration> {
        match self {
            Self::Idle { ttl } => Some(ttl),
            Self::Immutable | Self::Volatile { .. } => None,
        }
    }

    /// Whether retained state is still within its declared lifetime.
    fn is_live(self, age: Duration) -> bool {
        match self {
            Self::Immutable => true,
            Self::Volatile { ttl } | Self::Idle { ttl } => age < ttl,
        }
    }
}

/// A store's bounds. Memory counts against [`octocode_engine::memory::MEMORY`] alone, which refuses
/// an entry heavier than the whole budget; the disk tier has this one budget.
#[derive(Clone, Debug)]
pub struct CacheConfig {
    /// One store directory's budget, pruned oldest-first by modification
    /// time. It is also the largest single entry the disk accepts.
    pub disk_bytes: u64,
}

impl CacheConfig {
    /// The policy an unpartitioned or memory-only store runs under: its disk
    /// budget is the memory budget ([`octocode_engine::memory::MEMORY`]).
    /// Production persistent stores take their directory's share of
    /// [`TOTAL_DISK_BYTES`] ([`Directory::budget`], [`Self::url_captures`]).
    pub fn derived() -> Self {
        Self::for_memory(octocode_engine::memory::MEMORY.limit())
    }

    /// URL capture storage's share of [`TOTAL_DISK_BYTES`].
    #[must_use]
    pub const fn url_captures() -> Self {
        Self {
            disk_bytes: (TOTAL_DISK_BYTES / TOTAL_BUDGET_SHARES) * URL_CAPTURE_SHARES,
        }
    }

    fn for_memory(memory_bytes: usize) -> Self {
        Self {
            disk_bytes: memory_bytes as u64,
        }
    }
}

/// Retained state retrieved from its authoritative store.
#[derive(Clone, Debug)]
pub struct Cached<V> {
    pub value: Arc<V>,
}

/// How a store lays its values out on disk, after the entry header.
/// `limit` is the store's disk budget ([`CacheConfig::disk_bytes`]): the
/// largest value an entry holds, so a codec that expands its bytes on read
/// refuses a value that would exceed it, on either side. `None` is a value
/// the store does not keep, or bytes it reads as a miss.
pub trait DiskCodec<V> {
    fn encode(value: &V, limit: u64) -> Option<Vec<u8>>;
    fn decode(bytes: &[u8], limit: u64) -> Option<V>;

    /// What the value `bytes` decoded to weighs in the store's memory
    /// tier: its encoded size, unless the codec expands it.
    fn decoded_bytes(bytes: &[u8]) -> usize {
        bytes.len()
    }
}

/// A value as JSON: the layout of every store whose values are not bytes.
pub struct JsonCodec;

impl<V: Serialize + DeserializeOwned> DiskCodec<V> for JsonCodec {
    fn encode(value: &V, _limit: u64) -> Option<Vec<u8>> {
        serde_json::to_vec(value).ok()
    }

    fn decode(bytes: &[u8], _limit: u64) -> Option<V> {
        serde_json::from_slice(bytes).ok()
    }
}

#[derive(Clone, Copy)]
struct L1Meta {
    class: CacheClass,
    stamp: Option<SourceStamp>,
    bytes: usize,
}

fn entry_readable(meta: &fs::Metadata) -> bool {
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if (meta.permissions().mode() & 0o400) == 0 {
            return false;
        }
    }
    true
}

/// One authoritative state store; `C` lays values out on disk.
///
/// A cache-bypass scope (`storage.cache = false`) never bypasses a store: a
/// store holds continuation state or bookkeeping a later call depends on, and
/// with caching off the runtime opens none of its reuse stores (provider
/// answers, saved symbols and outlines, judgment windows).
pub struct Store<V, C = JsonCodec> {
    config: CacheConfig,
    tier: TierPolicy,
    memory: Option<Memo<Arc<CacheKey>, V, L1Meta>>,
    disk: Option<Disk>,
    codec: PhantomData<C>,
}

impl<V: Send + Sync + 'static, C: DiskCodec<V>> Store<V, C> {
    /// `disk: None` keeps the store in this process only.
    pub fn new(config: CacheConfig, disk: Option<PathBuf>) -> Self {
        let (tier, min_ttl) = disk.as_deref().map_or(
            (TierPolicy::StampValidated, None),
            Directory::defaults_for_path,
        );
        Self::new_with_tier(config, disk, tier).with_min_ttl(min_ttl)
    }

    /// Construct a [`Store`] with an explicit [`TierPolicy`].
    pub fn new_with_tier(config: CacheConfig, disk: Option<PathBuf>, tier: TierPolicy) -> Self {
        let memory = match (&disk, tier) {
            (Some(_), TierPolicy::AuthoritativeDisk) => None,
            (Some(_), TierPolicy::ContentAddressed) => Some(Memo::with_cost_tier(
                &octocode_engine::memory::MEMORY,
                CostTier::Expensive,
            )),
            (Some(_), TierPolicy::StampValidated) => {
                Some(Memo::new(&octocode_engine::memory::MEMORY))
            }
            (None, _) => Some(Memo::new(&octocode_engine::memory::MEMORY)),
        };
        Self {
            config,
            tier,
            memory,
            disk: disk.map(Disk::new),
            codec: PhantomData,
        }
    }

    /// Set a minimum entry TTL floor on the underlying [`Disk`] so
    /// [`Disk::trim`] skips opening `.entry` headers younger than `min_ttl`.
    #[must_use]
    pub fn with_min_ttl(mut self, min_ttl: Option<Duration>) -> Self {
        if let Some(disk) = &mut self.disk {
            disk.set_min_ttl(min_ttl);
        }
        self
    }

    pub fn get(&self, key: &CacheKey) -> Option<Cached<V>> {
        match &self.disk {
            Some(disk) => {
                if let Some(memory) = &self.memory
                    && let Some(hit) = Self::read_disk_l1(disk, memory, key)
                {
                    return Some(hit);
                }
                let (value, class, age, disk_bytes, stamp) =
                    disk.read::<V, C>(key, &self.config)?;
                let value = Arc::new(value);
                if let (Some(memory), Some(stamp)) = (&self.memory, stamp) {
                    let l1_ttl = match class {
                        CacheClass::Immutable => Some(None),
                        CacheClass::Idle { ttl } => Some(Some(ttl)),
                        CacheClass::Volatile { ttl } => {
                            ttl.checked_sub(age).filter(|rem| !rem.is_zero()).map(Some)
                        }
                    };
                    if let Some(ttl) = l1_ttl {
                        memory.insert_full(
                            Arc::new(key.clone()),
                            Arc::clone(&value),
                            L1Meta {
                                class,
                                stamp: Some(stamp),
                                bytes: disk_bytes,
                            },
                            disk_bytes,
                            ttl,
                            Instant::now(),
                        );
                    }
                }
                Some(Cached { value })
            }
            None => self.read_memory_only(key),
        }
    }

    fn read_disk_l1(
        disk: &Disk,
        memory: &Memo<Arc<CacheKey>, V, L1Meta>,
        key: &CacheKey,
    ) -> Option<Cached<V>> {
        let hit = memory.get(key)?;
        if !hit.meta.class.is_live(hit.age) {
            memory.remove(key);
            return None;
        }
        let cached_stamp = hit.meta.stamp?;
        let path = disk.file(key);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            memory.remove(key);
            return None;
        };
        if !entry_readable(&meta) || SourceStamp::of(&meta) != Some(cached_stamp) {
            memory.remove(key);
            return None;
        }
        if let Some(ttl) = hit.meta.class.idle() {
            let now = SystemTime::now();
            let modified = meta.modified().ok()?;
            match now.duration_since(modified) {
                Ok(age) if age >= ttl => {
                    memory.remove(key);
                    return None;
                }
                Err(ahead) if ahead.duration() > ttl => {
                    memory.remove(key);
                    return None;
                }
                Ok(age) if age >= ttl / disk::TOUCH_FRACTION => {
                    let Some(new_stamp) = Disk::touch_idle_file(&path) else {
                        memory.remove(key);
                        return None;
                    };
                    memory.insert_full(
                        Arc::new(key.clone()),
                        Arc::clone(&hit.value),
                        L1Meta {
                            class: hit.meta.class,
                            stamp: Some(new_stamp),
                            bytes: hit.meta.bytes,
                        },
                        hit.meta.bytes,
                        Some(ttl),
                        Instant::now(),
                    );
                }
                Ok(_) | Err(_) => {
                    memory.touch(key, ttl);
                }
            }
        }
        Some(Cached { value: hit.value })
    }

    fn read_memory_only(&self, key: &CacheKey) -> Option<Cached<V>> {
        let memory = self.memory.as_ref()?;
        let hit = memory.get(key)?;
        if !hit.meta.class.is_live(hit.age) {
            memory.remove(key);
            return None;
        }
        if let Some(ttl) = hit.meta.class.idle() {
            memory.touch(key, ttl);
        }
        Some(Cached { value: hit.value })
    }

    /// Store `value` (about `bytes` large) in the selected storage mode; an
    /// entry heavier than the memory budget, or than the disk budget on disk,
    /// is not stored at all. Returns
    /// the value, shared with the entry, and whether it was retained: a result
    /// continuation must check this before advertising saved pages. A store
    /// whose lock stays busy refuses it ([`disk::REUSE_LOCK_WAIT`]), so this is
    /// for what only later reuse reads.
    pub fn put_confirmed(
        &self,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) -> (Arc<V>, bool) {
        let (value, stored) = self.put_waiting(disk::Wait::Reuse, key, value, bytes, class);
        (value, stored.is_ok())
    }

    /// [`Self::put_confirmed`] for what its call's answer depends on: a busy
    /// store is waited out up to `deadline`, the request's own.
    pub fn put_until(
        &self,
        deadline: Instant,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) -> (Arc<V>, bool) {
        let (value, stored) = self.put_checked(deadline, key, value, bytes, class);
        (value, stored.is_ok())
    }

    /// [`Self::put_until`] saying why a write was not kept: a caller whose
    /// answer depends on the write reports the cause it can act on.
    pub fn put_checked(
        &self,
        deadline: Instant,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) -> (Arc<V>, Result<(), disk::NotStored>) {
        self.put_waiting(disk::Wait::Until(deadline), key, value, bytes, class)
    }

    /// Store `value`, waiting for a busy store as `wait` says ([`disk::Wait`]).
    fn put_waiting(
        &self,
        wait: disk::Wait,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) -> (Arc<V>, Result<(), disk::NotStored>) {
        if !class.is_live(Duration::ZERO) {
            return (Arc::new(value), Err(disk::NotStored::Refused));
        }
        if let Some(disk) = &self.disk {
            let saved = disk.write::<V, C>(&key, &value, class, &self.config, wait);
            let value = Arc::new(value);
            self.after_disk_write(disk, key, &value, bytes, class, saved.is_ok());
            return (value, saved);
        }
        let (value, kept) = self.keep_in_memory(key, value, bytes, class);
        (
            value,
            if kept {
                Ok(())
            } else {
                Err(disk::NotStored::Refused)
            },
        )
    }

    /// The memory tier after a disk write of `key` (`saved`: it was kept):
    /// the value beside the stamp of the file now on disk, or nothing.
    fn after_disk_write(
        &self,
        disk: &Disk,
        key: CacheKey,
        value: &Arc<V>,
        bytes: usize,
        class: CacheClass,
        saved: bool,
    ) {
        let Some(memory) = &self.memory else {
            return;
        };
        let stamp = (saved
            && matches!(
                self.tier,
                TierPolicy::ContentAddressed | TierPolicy::StampValidated
            ))
        .then(|| fs::symlink_metadata(disk.file(&key)).ok())
        .flatten()
        .and_then(|meta| SourceStamp::of(&meta));
        match stamp {
            Some(stamp) => {
                memory.insert_full(
                    Arc::new(key),
                    Arc::clone(value),
                    L1Meta {
                        class,
                        stamp: Some(stamp),
                        bytes,
                    },
                    bytes,
                    class.ttl(),
                    Instant::now(),
                );
            }
            None => memory.remove(&key),
        }
    }

    /// Keep `value` in a store with no disk; whether it was kept.
    fn keep_in_memory(
        &self,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) -> (Arc<V>, bool) {
        let Some(memory) = &self.memory else {
            return (Arc::new(value), false);
        };
        memory.insert_full(
            Arc::new(key),
            value,
            L1Meta {
                class,
                stamp: None,
                bytes,
            },
            bytes,
            class.ttl(),
            Instant::now(),
        )
    }

    /// Stage `value` under `key` (about `bytes` large) as one entry of
    /// `batch`, kept with the others by [`Batch::publish`]. An entry this
    /// store would refuse ([`Self::put_confirmed`]: an expired class, one
    /// heavier than its budget, a store it cannot write) refuses the batch.
    pub fn stage<'s>(
        &'s self,
        batch: &mut Batch<'s>,
        key: CacheKey,
        value: V,
        bytes: usize,
        class: CacheClass,
    ) {
        if !class.is_live(Duration::ZERO) {
            batch.refused = true;
            return;
        }
        let Some(disk) = &self.disk else {
            batch.settles.push(Box::new(move |written| {
                written && self.keep_in_memory(key, value, bytes, class).1
            }));
            return;
        };
        match disk.stage_value::<V, C>(&key, &value, class, &self.config, disk::Wait::Reuse) {
            Ok(file) => batch.files.push((disk, self.config.disk_bytes, file)),
            Err(_) => {
                batch.refused = true;
                return;
            }
        }
        let value = Arc::new(value);
        batch.settles.push(Box::new(move |published| {
            self.after_disk_write(disk, key, &value, bytes, class, published);
            published
        }));
    }

    /// Drop `key` from its authoritative store.
    pub fn remove(&self, key: &CacheKey) {
        if let Some(memory) = &self.memory {
            memory.remove(key);
        }
        if let Some(disk) = &self.disk {
            let _ = fs::remove_file(disk.file(key));
        }
    }

    /// [`Self::refresh`] of an entry its writer stored as `class`. An idle
    /// entry used less than `ttl / TOUCH_FRACTION` ago is live and keeps that
    /// use, as a read of it would: only its file's status is read, with no
    /// open or time update.
    pub fn refresh_as(&self, key: &CacheKey, class: CacheClass) -> bool {
        if let (Some(disk), Some(ttl)) = (&self.disk, class.idle())
            && fs::symlink_metadata(disk.file(key)).is_ok_and(|meta| {
                entry_readable(&meta)
                    && meta
                        .modified()
                        .ok()
                        .and_then(|used| SystemTime::now().duration_since(used).ok())
                        .is_some_and(|age| age < ttl / disk::TOUCH_FRACTION)
            })
        {
            return true;
        }
        self.refresh(key)
    }

    /// Whether `key` is retained, counting as a use of it.
    pub fn refresh(&self, key: &CacheKey) -> bool {
        match &self.disk {
            Some(disk) => {
                // Fast path: when L1 holds a stamp-matching entry whose idle
                // age is still fresher than `ttl / TOUCH_FRACTION`, skip the
                // double-open + `futimens` syscalls on disk.
                if let Some(memory) = &self.memory
                    && Self::read_disk_l1(disk, memory, key).is_some()
                {
                    return true;
                }
                let disk::TouchResult::Live(new_stamp) = disk.touch(key) else {
                    if let Some(memory) = &self.memory {
                        memory.remove(key);
                    }
                    return false;
                };
                if let Some(memory) = &self.memory
                    && let Some(hit) = memory.get(key)
                {
                    if let Some(stamp) = new_stamp {
                        memory.insert_full(
                            Arc::new(key.clone()),
                            hit.value,
                            L1Meta {
                                class: hit.meta.class,
                                stamp: Some(stamp),
                                bytes: hit.meta.bytes,
                            },
                            hit.meta.bytes,
                            hit.meta.class.ttl(),
                            Instant::now(),
                        );
                    } else {
                        memory.remove(key);
                    }
                }
                true
            }
            None => self.read_memory_only(key).is_some(),
        }
    }

    /// Give this store its own hard link to the file `source` holds under
    /// `key` ([`Disk::link`]). False leaves nothing to read back.
    pub fn link(&self, source: &Disk, key: &CacheKey) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|disk| disk.link(source, key, &self.config))
    }

    /// The lock file of `key`'s entry; `None` in memory.
    pub fn entry_lock(&self, key: &CacheKey) -> Option<PathBuf> {
        self.disk.as_ref().map(|disk| disk.entry_lock(key))
    }

    /// Run `update` holding `key`'s entry lock, so a read-modify-write of the
    /// entry excludes writers in other processes sharing the directory; a
    /// store in memory has none, and its caller orders its own writers. `None`
    /// when the lock stays busy past [`disk::REUSE_LOCK_WAIT`] or cannot be taken.
    pub fn with_entry_lock<T>(&self, key: &CacheKey, update: impl FnOnce() -> T) -> Option<T> {
        use octocode_io::lock::{LOCK_POLL, lock_within, open_lock_file};
        let _lock = match self.entry_lock(key) {
            Some(path) => {
                octocode_io::atomic::create_private_dir_all(path.parent()?).ok()?;
                let file = open_lock_file(&path).ok()?;
                Some(lock_within(file, disk::REUSE_LOCK_WAIT, LOCK_POLL).ok()?)
            }
            None => None,
        };
        Some(update())
    }

    /// The value bytes of this store's link for `key`.
    pub fn read_link(&self, key: &CacheKey) -> Option<Vec<u8>> {
        self.disk.as_ref()?.read_link(key, &self.config)
    }

    /// Whether this store still links `key`, counting as a use of the link
    /// ([`Disk::refresh_link`]); none in memory.
    pub fn refresh_link(&self, key: &CacheKey) -> bool {
        self.disk
            .as_ref()
            .is_some_and(|disk| disk.refresh_link(key))
    }

    pub fn clear_memory(&self) {
        if let Some(memory) = &self.memory {
            memory.clear();
        }
    }

    /// Entry files this store's disk tier published or tried to publish
    /// (none in memory).
    #[cfg(any(test, feature = "test-support"))]
    pub fn disk_writes(&self) -> usize {
        self.disk.as_ref().map_or(0, Disk::writes)
    }
}

/// Entries of several stores kept as one ([`Store::stage`]): each is encoded
/// and written to its own temp file when staged, before any lock. Then
/// [`Self::publish`] admits each run of entries that share a store
/// directory under one hold of its lock and one reservation of the bytes
/// they add, and renames them into place in the order staged. So entries
/// that name one another are published in the order a reader may follow
/// them, and the directory's budget is never exceeded: a run that does not
/// fit is published not at all.
#[must_use = "staged entries are kept only when the batch is published"]
#[derive(Default)]
pub struct Batch<'s> {
    /// The disk entries in order: each with its store's disk and budget.
    files: Vec<(&'s Disk, u64, disk::StagedFile)>,
    /// Each entry's memory tier once the batch is written (`true`: it was),
    /// in order; whether the entry was kept.
    settles: Vec<Box<dyn FnOnce(bool) -> bool + 's>>,
    /// An entry was refused when staged: nothing is published.
    refused: bool,
}

impl Batch<'_> {
    /// Keep every staged entry; whether all were kept. A store whose lock
    /// stays busy refuses as [`Store::put_confirmed`] does: this is for
    /// what only later reuse reads. Runs are written in order and the first
    /// that fails stops the batch, so an entry is published only after every
    /// entry staged before it; a rename that fails within a run leaves the
    /// entries before it published and the rest counted until the store's
    /// next scan.
    pub fn publish(mut self) -> bool {
        let written = !self.refused && self.write();
        self.settles
            .drain(..)
            .fold(written, |kept, settle| settle(written) && kept)
    }

    fn write(&mut self) -> bool {
        let mut at = 0;
        while at < self.files.len() {
            let disk = self.files[at].0;
            let end = at
                + self.files[at..]
                    .iter()
                    .take_while(|(other, ..)| disk.shares_directory(other))
                    .count();
            let budget = self.files[at..end]
                .iter()
                .map(|(_, budget, _)| *budget)
                .min()
                .unwrap_or(0);
            let mut run = self.files[at..end]
                .iter_mut()
                .map(|(.., file)| file)
                .collect::<Vec<_>>();
            if disk
                .publish_staged(&mut run, budget, disk::Wait::Reuse)
                .is_err()
            {
                return false;
            }
            at = end;
        }
        true
    }

    /// The temp file of the `index`th disk entry staged, while unpublished.
    #[cfg(test)]
    pub(crate) fn staged_temp(&self, index: usize) -> Option<&std::path::Path> {
        self.files.get(index)?.2.temp()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use disk::{ENTRY_READS, RESERVATIONS};

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod current_tests;

#[cfg(test)]
mod bypass_tests;

#[cfg(test)]
mod json_size_policy_tests;
