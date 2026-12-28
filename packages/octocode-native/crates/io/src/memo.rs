//! The one in-process memo outside the engine's own caches ([`crate`]):
//! `S3-FIFO` scan-resistant eviction, [`CostTier`]-weighted hit frequency, a
//! lifetime chosen per entry, shared (`Arc`) values, `128B` cacheline-padded
//! [`parking_lot::RwLock`] shards (`0` write locks on read hits), and poison-free
//! locks.
//!
//! Every memo draws on one [`MemoryBudget`] of bytes, shared with every other
//! memo built on the same budget: an insertion past it evicts the oldest
//! eviction candidates across all of them until within budget, and a value
//! larger than the whole budget is not kept. A memo sets no limit of its own.
//!
//! A read never serves an entry past its deadline. Its memory goes on a read
//! of its key, the next insertion into its memo, or, in a process that stays
//! up, [`MemoryBudget::sweep_expired_while_running`].
//!
//! Single flight is composed, not built in: a caller that must not run the
//! same load twice holds a `KeyedFlight` turn ([`crate::flight`]) around its
//! `get`-then-`insert`.
//!
//! A [`Memo`] is a typed front on its entries, which hold values and
//! metadata with their types erased: the order, expiry and accounting code is
//! compiled once per key type, not once per value type.
//!
//! A call run with `storage.cache = false` runs in a cache-bypass scope
//! ([`bypass`]). A memo of results a fresh request reuses opts in
//! ([`Memo::reusable`]): inside the scope it serves nothing and keeps
//! nothing. Every other memo (continuation state, what a server published,
//! revocations, learned bounds) ignores the scope.
mod budget;
mod bypass;

pub use budget::{
    BudgetAccounting, CapacityLoan, Charged, MemoryBudget, PinnedShared, Reservation, SharedCharge,
};
use budget::{Held, next_use};
pub use bypass::{
    EnteredBypass, enter_cache_bypass, is_cache_bypassed, scope_cache_bypass, with_cache_bypass,
};
use foldhash::fast::FixedState;
use parking_lot::{Mutex as FastMutex, RwLock};
use std::any::Any;
use std::borrow::Borrow;
use std::collections::{BTreeSet, HashMap, hash_map};
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Independent lock stripes per [`Memo`]: parallel workers hit disjoint shards
/// while [`MemoryBudget`] compares lock-free `oldest_used` stamps across them.
const SHARD_COUNT: usize = 32;
const GHOST_CAPACITY: usize = 64;
const SHARD_HASH_SEED: u64 = 0x517c_c1b7_2722_0a95;
const TABLE_HASH_SEED: u64 = 0x9e37_79b9_7f4a_7c15;
/// Marks shard candidates with proven reuse (`Main` with `freq >= 1`, or
/// `Small` with `freq >= 2`) so cold one-hit scan items (`freq == 0`) in any
/// shard are reclaimed first before eroding hot working-set entries.
const PROTECTED_CANDIDATE_BIT: u64 = 1_u64 << 62;

/// Eviction protection weight applied when a live entry is read.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CostTier {
    /// Default hit weight (`+1` capped at `3`).
    #[default]
    Standard,
    /// Streaming/scan-heavy memo (`+1` capped at `1`) so one-off passes yield
    /// quickly when budget pressure rises.
    Scan,
    /// High-rebuild-cost entry (`+2` capped at `3`) so expensive decoded or
    /// verified state resists transient scan churn.
    Expensive,
}

impl CostTier {
    fn record_hit(self, freq: &AtomicU8) {
        let (delta, cap) = match self {
            Self::Standard => (1_u8, 3_u8),
            Self::Scan => (1_u8, 1_u8),
            Self::Expensive => (2_u8, 3_u8),
        };
        let _ = freq.try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            let next = cur.saturating_add(delta).min(cap);
            (next != cur).then_some(next)
        });
    }
}

/// A hit: the shared value, the metadata stored with it, and its age.
#[derive(Debug)]
pub struct Hit<V, M> {
    pub value: Arc<V>,
    pub meta: M,
    pub age: Duration,
}

/// A stored value; only its memo's `V` is ever stored in it.
type Stored = Arc<dyn Any + Send + Sync>;
/// Stored metadata; only its memo's `M` is ever stored in it.
type StoredMeta = Box<dyn Any + Send>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum QueueKind {
    Small,
    Main,
}

enum Bucket {
    One(usize),
    Many(Vec<usize>),
}

struct Entry {
    value: Stored,
    /// Guarded individually so `M: Send` (not `Sync`) remains sound under a
    /// shard's shared read lock.
    meta: FastMutex<StoredMeta>,
    weight: usize,
    stored_at: Instant,
    expires_at: Option<Instant>,
    /// Monotonic queue order stamp updated under `write()` on insert, touch,
    /// and `S3-FIFO` promotion/reinsertion.
    queue_stamp: u64,
    /// Monotonic read/insert stamp updated lock-free on hits (`Relaxed`) for
    /// chronological inspection and first-promotion ordering.
    last_read: AtomicU64,
    /// `S3-FIFO` hit frequency (`0..=3`), incremented lock-free under `read()`.
    freq: AtomicU8,
}

struct Node<K> {
    /// Guarded individually so `K: Send` (without `K: Sync`) remains sound
    /// under a shard's shared read lock.
    key: FastMutex<K>,
    key_hash: u64,
    queue: QueueKind,
    prev: Option<usize>,
    next: Option<usize>,
    entry: Entry,
}

struct GhostRing {
    hashes: [u64; GHOST_CAPACITY],
    len: usize,
    cursor: usize,
}

impl GhostRing {
    const fn new() -> Self {
        Self {
            hashes: [0; GHOST_CAPACITY],
            len: 0,
            cursor: 0,
        }
    }

    fn record(&mut self, hash: u64) {
        if self.hashes[..self.len].contains(&hash) {
            return;
        }
        self.hashes[self.cursor] = hash;
        self.cursor = (self.cursor + 1) % GHOST_CAPACITY;
        if self.len < GHOST_CAPACITY {
            self.len += 1;
        }
    }

    fn take(&mut self, hash: u64) -> bool {
        let Some(pos) = self.hashes[..self.len].iter().position(|&h| h == hash) else {
            return false;
        };
        self.len -= 1;
        self.hashes[pos] = self.hashes[self.len];
        self.cursor = self.len % GHOST_CAPACITY;
        true
    }

    fn clear(&mut self) {
        self.len = 0;
        self.cursor = 0;
    }
}

/// Collections detached while locked and destroyed after the lock is released.
type Cleared<K> = (Vec<Option<Node<K>>>, BTreeSet<(Instant, usize)>);

struct Inner<K> {
    hasher: FixedState,
    index: HashMap<u64, Bucket, FixedState>,
    slots: Vec<Option<Node<K>>>,
    free_slots: Vec<usize>,
    entry_count: usize,
    small_head: Option<usize>,
    small_tail: Option<usize>,
    small_len: usize,
    small_weight: usize,
    main_head: Option<usize>,
    main_tail: Option<usize>,
    ghost: GhostRing,
    /// Only expiring entries occupy this index `(deadline, slot_idx)`; removal
    /// also removes the deadline without cloning `K`.
    expiry: BTreeSet<(Instant, usize)>,
    weight: usize,
    budget: &'static MemoryBudget,
}

impl<K: Hash + Eq> Inner<K> {
    fn key_hash<Q: Hash + ?Sized>(&self, key: &Q) -> u64 {
        self.hasher.hash_one(key)
    }

    fn find_slot_shared<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        let key_hash = self.key_hash(key);
        let matches = |idx: usize| {
            self.slots
                .get(idx)
                .and_then(Option::as_ref)
                .is_some_and(|node| (*node.key.lock()).borrow() == key)
        };
        match self.index.get(&key_hash)? {
            Bucket::One(idx) => matches(*idx).then_some(*idx),
            Bucket::Many(indices) => indices.iter().copied().find(|&idx| matches(idx)),
        }
    }

    fn find_slot_mut<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
    {
        let key_hash = self.key_hash(key);
        let slots = &mut self.slots;
        match self.index.get(&key_hash)? {
            Bucket::One(idx) => {
                let idx = *idx;
                slots
                    .get_mut(idx)
                    .and_then(Option::as_mut)
                    .is_some_and(|node| (*node.key.get_mut()).borrow() == key)
                    .then_some(idx)
            }
            Bucket::Many(indices) => {
                for &idx in indices {
                    if slots
                        .get_mut(idx)
                        .and_then(Option::as_mut)
                        .is_some_and(|node| (*node.key.get_mut()).borrow() == key)
                    {
                        return Some(idx);
                    }
                }
                None
            }
        }
    }

    fn insert_index(&mut self, key_hash: u64, idx: usize) {
        match self.index.entry(key_hash) {
            hash_map::Entry::Vacant(vacant) => {
                vacant.insert(Bucket::One(idx));
            }
            hash_map::Entry::Occupied(mut occupied) => match occupied.get_mut() {
                Bucket::One(existing) => {
                    let prev = *existing;
                    *occupied.get_mut() = Bucket::Many(vec![prev, idx]);
                }
                Bucket::Many(indices) => indices.push(idx),
            },
        }
    }

    fn remove_index(&mut self, key_hash: u64, idx: usize) {
        let hash_map::Entry::Occupied(mut occupied) = self.index.entry(key_hash) else {
            return;
        };
        match occupied.get_mut() {
            Bucket::One(existing) => {
                if *existing == idx {
                    occupied.remove();
                }
            }
            Bucket::Many(indices) => {
                if let Some(pos) = indices.iter().position(|&cur| cur == idx) {
                    indices.swap_remove(pos);
                }
                if indices.len() == 1 {
                    let remaining = indices[0];
                    *occupied.get_mut() = Bucket::One(remaining);
                } else if indices.is_empty() {
                    occupied.remove();
                }
            }
        }
    }

    fn alloc_slot(&mut self, node: Node<K>) -> usize {
        let key_hash = node.key_hash;
        let idx = if let Some(idx) = self.free_slots.pop() {
            self.slots[idx] = Some(node);
            idx
        } else {
            let idx = self.slots.len();
            self.slots.push(Some(node));
            idx
        };
        self.entry_count += 1;
        self.insert_index(key_hash, idx);
        idx
    }

    fn push_back_queue(&mut self, idx: usize, queue: QueueKind) {
        let Some(entry_weight) = self
            .slots
            .get_mut(idx)
            .and_then(Option::as_mut)
            .map(|node| {
                node.queue = queue;
                node.next = None;
                node.prev = match queue {
                    QueueKind::Small => self.small_tail,
                    QueueKind::Main => self.main_tail,
                };
                node.entry.weight
            })
        else {
            return;
        };
        match queue {
            QueueKind::Small => {
                if let Some(prev_idx) = self.small_tail {
                    if let Some(prev_node) = self.slots[prev_idx].as_mut() {
                        prev_node.next = Some(idx);
                    }
                } else {
                    self.small_head = Some(idx);
                }
                self.small_tail = Some(idx);
                self.small_len += 1;
                self.small_weight = self.small_weight.saturating_add(entry_weight);
            }
            QueueKind::Main => {
                if let Some(prev_idx) = self.main_tail {
                    if let Some(prev_node) = self.slots[prev_idx].as_mut() {
                        prev_node.next = Some(idx);
                    }
                } else {
                    self.main_head = Some(idx);
                }
                self.main_tail = Some(idx);
            }
        }
    }

    fn unlink_node(&mut self, idx: usize) {
        let Some((queue, prev, next, entry_weight)) = self
            .slots
            .get_mut(idx)
            .and_then(Option::as_mut)
            .map(|node| {
                let info = (node.queue, node.prev, node.next, node.entry.weight);
                node.prev = None;
                node.next = None;
                info
            })
        else {
            return;
        };
        if let Some(prev_idx) = prev {
            if let Some(prev_node) = self.slots[prev_idx].as_mut() {
                prev_node.next = next;
            }
        } else {
            match queue {
                QueueKind::Small => self.small_head = next,
                QueueKind::Main => self.main_head = next,
            }
        }
        if let Some(next_idx) = next {
            if let Some(next_node) = self.slots[next_idx].as_mut() {
                next_node.prev = prev;
            }
        } else {
            match queue {
                QueueKind::Small => self.small_tail = prev,
                QueueKind::Main => self.main_tail = prev,
            }
        }
        if queue == QueueKind::Small {
            self.small_len = self.small_len.saturating_sub(1);
            self.small_weight = self.small_weight.saturating_sub(entry_weight);
        }
    }

    fn candidate_queue(&self) -> Option<QueueKind> {
        match (self.small_head, self.main_head) {
            (None, None) => None,
            (Some(_), None) => Some(QueueKind::Small),
            (None, Some(_)) => Some(QueueKind::Main),
            (Some(s_idx), Some(m_idx)) => {
                let Some(s_node) = self.slots[s_idx].as_ref() else {
                    return Some(QueueKind::Main);
                };
                let Some(m_node) = self.slots[m_idx].as_ref() else {
                    return Some(QueueKind::Small);
                };
                let s_stamp = s_node.entry.queue_stamp;
                let m_stamp = m_node.entry.queue_stamp;
                let s_freq = s_node.entry.freq.load(Ordering::Relaxed);
                let m_freq = m_node.entry.freq.load(Ordering::Relaxed);
                let small_over_target = self.small_weight > self.weight / 10;
                if (m_freq > 0 && s_freq == 0)
                    || (small_over_target && (self.small_len > 1 || s_stamp <= m_stamp))
                {
                    Some(QueueKind::Small)
                } else {
                    Some(QueueKind::Main)
                }
            }
        }
    }

    fn compute_oldest_used(&self) -> u64 {
        let head = match self.candidate_queue() {
            Some(QueueKind::Small) => self.small_head,
            Some(QueueKind::Main) => self.main_head,
            None => None,
        };
        head.and_then(|idx| {
            self.slots[idx].as_ref().map(|node| {
                let freq = node.entry.freq.load(Ordering::Relaxed);
                let protected = (node.queue == QueueKind::Main && freq >= 1) || freq >= 2;
                if protected {
                    PROTECTED_CANDIDATE_BIT | node.entry.queue_stamp
                } else {
                    node.entry.queue_stamp
                }
            })
        })
        .unwrap_or(u64::MAX)
    }

    fn remove_slot(&mut self, idx: usize) -> Option<(K, Entry, u64, QueueKind)> {
        self.unlink_node(idx);
        let node = self.slots.get_mut(idx)?.take()?;
        self.free_slots.push(idx);
        self.entry_count = self.entry_count.saturating_sub(1);
        self.remove_index(node.key_hash, idx);
        if let Some(deadline) = node.entry.expires_at {
            self.expiry.remove(&(deadline, idx));
        }
        self.weight = self.weight.saturating_sub(node.entry.weight);
        self.budget.release(node.entry.weight);
        Some((node.key.into_inner(), node.entry, node.key_hash, node.queue))
    }

    fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<(K, Entry)>
    where
        K: Borrow<Q>,
    {
        let idx = self.find_slot_mut(key)?;
        self.remove_slot(idx).map(|(key, entry, _, _)| (key, entry))
    }

    /// Take out what expired at `now`, for the caller to drop after unlocking:
    /// freeing a large value should not stall a read of this memo.
    fn expire(&mut self, now: Instant) -> Vec<(K, Entry)> {
        let mut expired = Vec::new();
        while self
            .expiry
            .first()
            .is_some_and(|(deadline, _)| *deadline <= now)
        {
            let Some((_, idx)) = self.expiry.pop_first() else {
                break;
            };
            if let Some((key, entry, _, _)) = self.remove_slot(idx) {
                expired.push((key, entry));
            }
        }
        expired
    }

    /// Detach retained state under the lock; its destructors run after unlock.
    fn clear(&mut self) -> Cleared<K> {
        let slots = std::mem::take(&mut self.slots);
        let expiry = std::mem::take(&mut self.expiry);
        self.index.clear();
        self.free_slots.clear();
        self.entry_count = 0;
        self.small_head = None;
        self.small_tail = None;
        self.small_len = 0;
        self.small_weight = 0;
        self.main_head = None;
        self.main_tail = None;
        self.ghost.clear();
        self.budget.release(self.weight);
        self.weight = 0;
        (slots, expiry)
    }
}

impl<K> Drop for Inner<K> {
    /// A dropped memo (one an engine owned) returns what it held.
    fn drop(&mut self) {
        self.budget.release(self.weight);
    }
}

#[repr(align(128))]
struct Shard<K> {
    oldest_used: AtomicU64,
    inner: RwLock<Inner<K>>,
}

impl<K: Hash + Eq> Shard<K> {
    fn new(budget: &'static MemoryBudget, shard_index: usize) -> Self {
        let seed = TABLE_HASH_SEED ^ (shard_index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        Self {
            oldest_used: AtomicU64::new(u64::MAX),
            inner: RwLock::new(Inner {
                hasher: FixedState::with_seed(seed),
                index: HashMap::with_hasher(FixedState::with_seed(seed ^ 0xa076_1d64_78bd_642f)),
                slots: Vec::new(),
                free_slots: Vec::new(),
                entry_count: 0,
                small_head: None,
                small_tail: None,
                small_len: 0,
                small_weight: 0,
                main_head: None,
                main_tail: None,
                ghost: GhostRing::new(),
                expiry: BTreeSet::new(),
                weight: 0,
                budget,
            }),
        }
    }
}

struct Shards<K> {
    shards: [Shard<K>; SHARD_COUNT],
    hasher: FixedState,
    tier: CostTier,
}

impl<K: Hash + Eq> Shards<K> {
    fn new(budget: &'static MemoryBudget, tier: CostTier) -> Self {
        Self {
            shards: std::array::from_fn(|index| Shard::new(budget, index)),
            hasher: FixedState::with_seed(SHARD_HASH_SEED),
            tier,
        }
    }

    fn index_for<Q: Hash + ?Sized>(&self, key: &Q) -> usize {
        let hash = self.hasher.hash_one(key);
        let mixed = (hash >> 32) ^ hash;
        usize::try_from(mixed & ((SHARD_COUNT as u64) - 1)).unwrap_or(0)
    }

    fn shard_for<Q: Hash + ?Sized>(&self, key: &Q) -> &Shard<K> {
        &self.shards[self.index_for(key)]
    }
}

/// One memo's entries, whatever its value and metadata types.
struct Entries<K> {
    budget: &'static MemoryBudget,
    tier: CostTier,
    inner: OnceLock<Arc<Shards<K>>>,
}

impl<K: Hash + Eq + Ord + Clone + Send + 'static> Entries<K> {
    const fn new(budget: &'static MemoryBudget, tier: CostTier) -> Self {
        Self {
            budget,
            tier,
            inner: OnceLock::new(),
        }
    }

    fn shards(&self) -> &Arc<Shards<K>> {
        self.inner.get_or_init(|| {
            let shards = Arc::new(Shards::new(self.budget, self.tier));
            self.budget.register(Arc::clone(&shards) as Arc<dyn Held>);
            shards
        })
    }

    #[cfg(test)]
    fn all_unlocked(&self) -> bool {
        self.inner.get().is_none_or(|shards| {
            shards
                .shards
                .iter()
                .all(|shard| shard.inner.try_write().is_some())
        })
    }

    #[cfg(test)]
    fn shard_for<Q: Hash + ?Sized>(&self, key: &Q) -> &Shard<K> {
        self.shards().shard_for(key)
    }

    #[cfg(test)]
    fn raw_shards(&self) -> &[Shard<K>; SHARD_COUNT] {
        &self.shards().shards
    }

    #[cfg(test)]
    fn oldest_candidate(&self) -> Option<u64> {
        Held::oldest(self.shards().as_ref())
    }

    /// Visit the unexpired entry for `key` while holding only a shared read
    /// lock (`0` shard write locks on live hits).
    fn get_with_at<Q: Hash + Eq + ?Sized, R>(
        &self,
        key: &Q,
        now: Instant,
        visit: impl FnOnce(&Stored, &(dyn Any + Send), Duration) -> Option<R>,
    ) -> Option<R>
    where
        K: Borrow<Q>,
    {
        let shards = self.shards();
        let shard = shards.shard_for(key);
        {
            let inner = shard.inner.read();
            let idx = inner.find_slot_shared(key)?;
            let node = inner.slots[idx].as_ref()?;
            if node.entry.expires_at.is_none_or(|deadline| deadline > now) {
                shards.tier.record_hit(&node.entry.freq);
                node.entry.last_read.store(next_use(), Ordering::Relaxed);
                let age = now.saturating_duration_since(node.entry.stored_at);
                let meta_guard = node.entry.meta.lock();
                return visit(&node.entry.value, &**meta_guard, age);
            }
        }
        // Expired on read: upgrade to write lock, re-verify, and remove.
        let expired = {
            let mut inner = shard.inner.write();
            let is_expired = inner
                .find_slot_mut(key)
                .and_then(|idx| inner.slots[idx].as_ref())
                .is_some_and(|node| {
                    node.entry
                        .expires_at
                        .is_some_and(|deadline| deadline <= now)
                });
            if is_expired {
                let removed = inner.remove(key);
                shard
                    .oldest_used
                    .store(inner.compute_oldest_used(), Ordering::Release);
                removed
            } else {
                None
            }
        };
        drop(expired);
        None
    }

    fn touch<Q: Hash + Eq + ?Sized>(&self, key: &Q, ttl: Duration)
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        let shard = self.shards().shard_for(key);
        let (was_due, due) = {
            let mut inner = shard.inner.write();
            let Some(idx) = inner.find_slot_mut(key) else {
                return;
            };
            let due = now.checked_add(ttl);
            let Some((was_due, queue)) = inner.slots[idx].as_mut().map(|node| {
                let was_due = node.entry.expires_at;
                node.entry.stored_at = now;
                node.entry.expires_at = due;
                let stamp = next_use();
                node.entry.queue_stamp = stamp;
                *node.entry.last_read.get_mut() = stamp;
                (was_due, node.queue)
            }) else {
                return;
            };
            if let Some(deadline) = was_due {
                inner.expiry.remove(&(deadline, idx));
            }
            if let Some(deadline) = due {
                inner.expiry.insert((deadline, idx));
            }
            inner.unlink_node(idx);
            inner.push_back_queue(idx, queue);
            shard
                .oldest_used
                .store(inner.compute_oldest_used(), Ordering::Release);
            (was_due, due)
        };
        // A later deadline is found when the old one comes: the usual read
        // that restarts a lifetime reaches nothing outside this memo.
        if let Some(deadline) = due
            && was_due.is_none_or(|was_due| deadline < was_due)
        {
            self.budget.note_deadline(deadline);
        }
    }

    /// [`Memo::insert_full`] of an erased value; whether it was kept.
    fn insert(
        &self,
        key: K,
        value: Stored,
        meta: StoredMeta,
        weight: usize,
        ttl: Option<Duration>,
        stored_at: Instant,
    ) -> bool {
        let shard = self.shards().shard_for(&key);
        let (expired, replaced, deadline, inserted_idx) = {
            let mut inner = shard.inner.write();
            let replaced = inner.remove(&key);
            let now = Instant::now();
            if weight > self.budget.limit()
                || ttl.is_some_and(|ttl| now.saturating_duration_since(stored_at) >= ttl)
            {
                shard
                    .oldest_used
                    .store(inner.compute_oldest_used(), Ordering::Release);
                drop(inner);
                drop(replaced);
                return false;
            }
            let expired = inner.expire(now);
            let expires_at = ttl.and_then(|ttl| stored_at.checked_add(ttl));
            let key_hash = inner.key_hash(&key);
            let queue = if inner.ghost.take(key_hash) {
                QueueKind::Main
            } else {
                QueueKind::Small
            };
            inner.weight = inner.weight.saturating_add(weight);
            self.budget.charge(weight);
            let stamp = next_use();
            let idx = inner.alloc_slot(Node {
                key: FastMutex::new(key),
                key_hash,
                queue,
                prev: None,
                next: None,
                entry: Entry {
                    value: Arc::clone(&value),
                    meta: FastMutex::new(meta),
                    weight,
                    stored_at,
                    expires_at,
                    queue_stamp: stamp,
                    last_read: AtomicU64::new(stamp),
                    freq: AtomicU8::new(0),
                },
            });
            if let Some(deadline) = expires_at {
                inner.expiry.insert((deadline, idx));
            }
            inner.push_back_queue(idx, queue);
            shard
                .oldest_used
                .store(inner.compute_oldest_used(), Ordering::Release);
            (expired, replaced, expires_at, idx)
        };
        drop(replaced);
        drop(expired);
        // Outside this memo's lock: reclaiming locks each memo in turn.
        if let Some(deadline) = deadline {
            self.budget.note_deadline(deadline);
        }
        self.budget.reclaim();
        // Reclaim can evict this insertion; a concurrent writer can also
        // replace its key, so slot & Arc pointer identity proves retention.
        shard
            .inner
            .read()
            .slots
            .get(inserted_idx)
            .and_then(Option::as_ref)
            .is_some_and(|node| Arc::ptr_eq(&node.entry.value, &value))
    }

    fn remove<Q: Hash + Eq + ?Sized>(&self, key: &Q)
    where
        K: Borrow<Q>,
    {
        let shard = self.shards().shard_for(key);
        let removed = {
            let mut inner = shard.inner.write();
            let removed = inner.remove(key);
            shard
                .oldest_used
                .store(inner.compute_oldest_used(), Ordering::Release);
            removed
        };
        drop(removed);
    }

    fn charge<Q: Hash + Eq + ?Sized>(&self, key: &Q, extra: usize) -> bool
    where
        K: Borrow<Q>,
    {
        let shard = self.shards().shard_for(key);
        let mut inner = shard.inner.write();
        let now = Instant::now();
        let Some(idx) = inner.find_slot_mut(key) else {
            return false;
        };
        let Some(node) = inner.slots[idx].as_mut() else {
            return false;
        };
        if node
            .entry
            .expires_at
            .is_some_and(|deadline| deadline <= now)
            || !self.budget.try_charge(extra)
        {
            return false;
        }
        node.entry.weight += extra;
        let in_small = node.queue == QueueKind::Small;
        if in_small {
            inner.small_weight = inner.small_weight.saturating_add(extra);
        }
        inner.weight = inner.weight.saturating_add(extra);
        shard
            .oldest_used
            .store(inner.compute_oldest_used(), Ordering::Release);
        true
    }

    fn clear(&self) {
        let Some(shards) = self.inner.get() else {
            return;
        };
        for shard in &shards.shards {
            let removed = {
                let mut inner = shard.inner.write();
                let cleared = inner.clear();
                shard.oldest_used.store(u64::MAX, Ordering::Release);
                cleared
            };
            drop(removed);
        }
    }

    fn len(&self) -> usize {
        let Some(shards) = self.inner.get() else {
            return 0;
        };
        shards
            .shards
            .iter()
            .map(|shard| shard.inner.read().entry_count)
            .sum()
    }

    fn contents(&self) -> (Vec<K>, usize) {
        let Some(shards) = self.inner.get() else {
            return (Vec::new(), 0);
        };
        let mut keyed = Vec::new();
        let mut total_weight = 0usize;
        for shard in &shards.shards {
            let inner = shard.inner.read();
            total_weight = total_weight.saturating_add(inner.weight);
            keyed.extend(inner.slots.iter().flatten().map(|node| {
                (
                    node.entry.last_read.load(Ordering::Relaxed),
                    node.key.lock().clone(),
                )
            }));
        }
        keyed.sort_unstable_by_key(|(used, _)| *used);
        (
            keyed.into_iter().map(|(_, key)| key).collect(),
            total_weight,
        )
    }
}

pub struct Memo<K, V, M = ()> {
    entries: Entries<K>,
    /// Holds results a fresh request reuses, which a cache-bypass scope
    /// bypasses ([`Self::reusable`]).
    reusable: bool,
    /// The type of every value and metadata stored in `entries`.
    types: PhantomData<fn() -> (V, M)>,
}

impl<
    K: Hash + Eq + Ord + Clone + Send + 'static,
    V: Send + Sync + 'static,
    M: Clone + Send + 'static,
> Memo<K, V, M>
{
    /// A memo drawing on `budget`, shared with every memo built on it.
    pub const fn new(budget: &'static MemoryBudget) -> Self {
        Self::with_cost_tier(budget, CostTier::Standard)
    }

    /// A memo drawing on `budget` with explicit [`CostTier`] hit protection.
    pub const fn with_cost_tier(budget: &'static MemoryBudget, tier: CostTier) -> Self {
        Self {
            entries: Entries::new(budget, tier),
            reusable: false,
            types: PhantomData,
        }
    }

    /// This memo as a cache of results a fresh request reuses (`storage.cache`):
    /// inside a cache-bypass scope ([`is_cache_bypassed`]) a read misses and
    /// an insert drops the key's entry and keeps nothing, so no call reuses
    /// what another computed. Only for entries whose loss costs a recompute
    /// and changes no answer; continuation state, what a server published or
    /// what a refusal taught never opts in.
    #[must_use]
    pub const fn reusable(mut self) -> Self {
        self.reusable = true;
        self
    }

    /// Whether this memo serves and keeps nothing right now: it holds reused
    /// results and the running code is in a cache-bypass scope.
    fn bypassed(&self) -> bool {
        self.reusable && is_cache_bypassed()
    }

    /// Maximum byte weight [`Self`]'s shared [`MemoryBudget`] can retain.
    pub fn budget_limit(&self) -> usize {
        self.entries.budget.limit()
    }

    /// The unexpired entry for `key`, recording a lock-free read hit.
    pub fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<Hit<V, M>>
    where
        K: Borrow<Q>,
    {
        self.get_at(key, Instant::now())
    }

    /// Visit a live entry while the shard's shared read lock is held (`0` write
    /// locks on live hits). Acquiring a [`PinnedShared`] guard inside `visit`
    /// prevents any concurrent eviction from dropping the entry before its
    /// [`SharedCharge`] is pinned.
    pub fn get_with<Q: Hash + Eq + ?Sized, R>(
        &self,
        key: &Q,
        visit: impl FnOnce(&Arc<V>, &M, Duration) -> R,
    ) -> Option<R>
    where
        K: Borrow<Q>,
    {
        self.get_with_at(key, Instant::now(), visit)
    }

    /// Visit a live entry while the shard's shared read lock is held,
    /// returning `None` when the key misses, is expired, or `visit` declines.
    pub fn get_try_with<Q: Hash + Eq + ?Sized, R>(
        &self,
        key: &Q,
        visit: impl FnOnce(&Arc<V>, &M, Duration) -> Option<R>,
    ) -> Option<R>
    where
        K: Borrow<Q>,
    {
        self.get_try_with_at(key, Instant::now(), visit)
    }

    fn get_at<Q: Hash + Eq + ?Sized>(&self, key: &Q, now: Instant) -> Option<Hit<V, M>>
    where
        K: Borrow<Q>,
    {
        self.get_with_at(key, now, |value, meta, age| Hit {
            value: Arc::clone(value),
            meta: meta.clone(),
            age,
        })
    }

    fn get_with_at<Q: Hash + Eq + ?Sized, R>(
        &self,
        key: &Q,
        now: Instant,
        visit: impl FnOnce(&Arc<V>, &M, Duration) -> R,
    ) -> Option<R>
    where
        K: Borrow<Q>,
    {
        self.get_try_with_at(key, now, |value, meta, age| Some(visit(value, meta, age)))
    }

    fn get_try_with_at<Q: Hash + Eq + ?Sized, R>(
        &self,
        key: &Q,
        now: Instant,
        visit: impl FnOnce(&Arc<V>, &M, Duration) -> Option<R>,
    ) -> Option<R>
    where
        K: Borrow<Q>,
    {
        if self.bypassed() {
            return None;
        }
        let mut visit = Some(visit);
        self.entries.get_with_at(key, now, |stored, meta, age| {
            let value = Arc::clone(stored).downcast::<V>().ok()?;
            let meta = meta.downcast_ref::<M>()?;
            let f = visit.take()?;
            f(&value, meta, age)
        })
    }

    /// Restart the lifetime of `key`'s entry: its age counts from now and it
    /// expires `ttl` from now. A missing entry is left alone.
    pub fn touch<Q: Hash + Eq + ?Sized>(&self, key: &Q, ttl: Duration)
    where
        K: Borrow<Q>,
    {
        if !self.bypassed() {
            self.entries.touch(key, ttl);
        }
    }

    /// Store `value` for `key` (replacing any entry) with no metadata.
    pub fn insert(
        &self,
        key: K,
        value: impl Into<Arc<V>>,
        weight: usize,
        ttl: Option<Duration>,
    ) -> (Arc<V>, bool)
    where
        M: Default,
    {
        self.insert_full(key, value, M::default(), weight, ttl, Instant::now())
    }

    /// Store `value`, `weight` bytes, for `key`, replacing any entry; then
    /// expired entries go first, and the budget's eviction candidates across
    /// its memos until it holds. Returns the value and whether it was kept:
    /// one heavier than the whole budget, or already expired, is returned to
    /// its caller without displacing anything (an entry it replaces is still
    /// dropped). Inside a cache-bypass scope a [`Self::reusable`] memo drops
    /// the key's entry and keeps nothing: no later call reads a stale one.
    pub fn insert_full(
        &self,
        key: K,
        value: impl Into<Arc<V>>,
        meta: M,
        weight: usize,
        ttl: Option<Duration>,
        stored_at: Instant,
    ) -> (Arc<V>, bool) {
        let value = value.into();
        if self.bypassed() {
            self.entries.remove(&key);
            return (value, false);
        }
        let stored: Stored = value.clone();
        let kept = self
            .entries
            .insert(key, stored, Box::new(meta), weight, ttl, stored_at);
        (value, kept)
    }

    pub fn remove<Q: Hash + Eq + ?Sized>(&self, key: &Q)
    where
        K: Borrow<Q>,
    {
        self.entries.remove(key);
    }

    /// Charge `extra` more bytes to the live entry for `key`, for what its
    /// value learned after it was stored. One step under the lock: the entry's
    /// weight, this memo's and the budget's grow together, or none does. It
    /// is refused (false, nothing changed) when no live entry holds `key`, or
    /// when the budget cannot hold `extra` without reclaiming, since reclaiming
    /// could evict this very entry; the caller then keeps nothing it learned.
    /// Inside a cache-bypass scope a [`Self::reusable`] memo holds no entry
    /// to charge.
    pub fn charge<Q: Hash + Eq + ?Sized>(&self, key: &Q, extra: usize) -> bool
    where
        K: Borrow<Q>,
    {
        !self.bypassed() && self.entries.charge(key, extra)
    }

    pub fn clear(&self) {
        self.entries.clear();
    }

    /// Entries held, expired ones included until they are released.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Keys from least to most recently used, and their total weight.
    pub fn contents(&self) -> (Vec<K>, usize) {
        self.entries.contents()
    }
}

impl<K: Hash + Eq + Ord + Clone + Send> Held for Shards<K> {
    fn clear(&self) {
        for shard in &self.shards {
            let removed = {
                let mut inner = shard.inner.write();
                let cleared = inner.clear();
                shard.oldest_used.store(u64::MAX, Ordering::Release);
                cleared
            };
            drop(removed);
        }
    }

    fn oldest(&self) -> Option<u64> {
        self.shards
            .iter()
            .map(|shard| shard.oldest_used.load(Ordering::Acquire))
            .filter(|&used| used < u64::MAX)
            .min()
    }

    fn evict_oldest(
        &self,
        used: u64,
        ceiling: u64,
        limit: usize,
        max_entries: usize,
        max_bytes: usize,
    ) -> bool {
        let batch_ceiling = if (used & PROTECTED_CANDIDATE_BIT) == 0 {
            ceiling.min(PROTECTED_CANDIDATE_BIT - 1)
        } else {
            ceiling
        };
        for (shard_idx, shard) in self.shards.iter().enumerate() {
            if shard.oldest_used.load(Ordering::Acquire) > used {
                continue;
            }
            let other_shard_min = self
                .shards
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != shard_idx)
                .map(|(_, other)| other.oldest_used.load(Ordering::Acquire))
                .min()
                .unwrap_or(u64::MAX);
            let shard_ceiling = batch_ceiling.min(other_shard_min);
            let mut evicted: Vec<(K, Entry)> = Vec::new();
            let expired = {
                let mut inner = shard.inner.write();
                let expired = if inner.expiry.is_empty() {
                    Vec::new()
                } else {
                    inner.expire(Instant::now())
                };
                if !expired.is_empty() {
                    shard
                        .oldest_used
                        .store(inner.compute_oldest_used(), Ordering::Release);
                    expired
                } else {
                    let mut freed_bytes = 0usize;
                    while evicted.len() < max_entries
                        && (evicted.is_empty()
                            || (freed_bytes < max_bytes && inner.budget.charged() > limit))
                    {
                        let bound = if evicted.is_empty() {
                            used
                        } else {
                            shard_ceiling
                        };
                        if inner.compute_oldest_used() > bound {
                            break;
                        }
                        let Some(queue) = inner.candidate_queue() else {
                            break;
                        };
                        let head_idx = match queue {
                            QueueKind::Small => inner.small_head,
                            QueueKind::Main => inner.main_head,
                        };
                        let Some(idx) = head_idx else {
                            break;
                        };
                        let freq = inner.slots[idx]
                            .as_mut()
                            .map_or(0, |node| *node.entry.freq.get_mut());
                        if freq > 0 {
                            inner.unlink_node(idx);
                            if let Some(node) = inner.slots[idx].as_mut() {
                                *node.entry.freq.get_mut() = freq - 1;
                                let read_at = *node.entry.last_read.get_mut();
                                node.entry.queue_stamp = if read_at > node.entry.queue_stamp {
                                    read_at
                                } else {
                                    next_use()
                                };
                            }
                            inner.push_back_queue(idx, QueueKind::Main);
                            continue;
                        }
                        if let Some((key, entry, key_hash, evicted_from)) = inner.remove_slot(idx) {
                            if evicted_from == QueueKind::Small {
                                inner.ghost.record(key_hash);
                            }
                            freed_bytes = freed_bytes.saturating_add(entry.weight);
                            evicted.push((key, entry));
                        } else {
                            break;
                        }
                    }
                    shard
                        .oldest_used
                        .store(inner.compute_oldest_used(), Ordering::Release);
                    Vec::new()
                }
            };
            let freed = !expired.is_empty() || !evicted.is_empty();
            drop(expired);
            drop(evicted);
            if freed {
                return true;
            }
        }
        false
    }

    fn sweep(&self, now: Instant) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for shard in &self.shards {
            let (expired, next) = {
                let mut inner = shard.inner.write();
                let expired = inner.expire(now);
                if !expired.is_empty() {
                    shard
                        .oldest_used
                        .store(inner.compute_oldest_used(), Ordering::Release);
                }
                let next = inner.expiry.first().map(|(deadline, _)| *deadline);
                (expired, next)
            };
            drop(expired);
            if let Some(deadline) = next {
                earliest = Some(earliest.map_or(deadline, |cur| cur.min(deadline)));
            }
        }
        earliest
    }
}

#[cfg(test)]
mod tests;
