//! The one in-process memo outside the engine's own caches ([`crate`]):
//! least-recently-used order, a lifetime chosen per entry, shared (`Arc`)
//! values, and a lock that recovers from poisoning instead of skipping work.
//!
//! Every memo draws on one [`MemoryBudget`] of bytes, shared with every other
//! memo built on the same budget: an insertion past it evicts the least
//! recently used entries of all of them, oldest first, and a value larger
//! than the whole budget is not kept. A memo sets no limit of its own.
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
mod budget;

use budget::{Held, next_use};
pub use budget::{MemoryBudget, Reservation};
use lru::LruCache;
use std::any::Any;
use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Independent lock stripes per [`Memo`]: parallel workers hit disjoint shards
/// while [`MemoryBudget`] still compares global `used` stamps across all of them.
const SHARD_COUNT: usize = 32;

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

struct Entry {
    value: Stored,
    meta: StoredMeta,
    weight: usize,
    stored_at: Instant,
    expires_at: Option<Instant>,
    /// When it was last stored or read, in the budget's use order.
    used: u64,
}

/// Collections detached while locked and destroyed after the lock is released.
type Cleared<K> = (LruCache<K, Entry>, BTreeSet<(Instant, K)>);

struct Inner<K> {
    entries: LruCache<K, Entry>,
    /// Only expiring entries occupy this index; removal also removes the deadline.
    expiry: BTreeSet<(Instant, K)>,
    weight: usize,
    budget: &'static MemoryBudget,
}

impl<K: Hash + Eq + Ord + Clone> Inner<K> {
    fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<(K, Entry)>
    where
        K: Borrow<Q>,
    {
        let (key, entry) = self.entries.pop_entry(key)?;
        self.forget(&key, &entry);
        Some((key, entry))
    }

    fn forget(&mut self, key: &K, entry: &Entry) {
        self.weight = self.weight.saturating_sub(entry.weight);
        self.budget.release(entry.weight);
        if let Some(deadline) = entry.expires_at {
            self.expiry.remove(&(deadline, key.clone()));
        }
    }

    /// Take out what expired at `now`, for the caller to drop after unlocking:
    /// freeing a large value should not stall a read of this memo.
    fn expire(&mut self, now: Instant) -> Vec<Entry> {
        let mut expired = Vec::new();
        while self
            .expiry
            .first()
            .is_some_and(|(deadline, _)| *deadline <= now)
        {
            let Some((_, key)) = self.expiry.pop_first() else {
                break;
            };
            if let Some(entry) = self.entries.pop(&key) {
                self.weight = self.weight.saturating_sub(entry.weight);
                self.budget.release(entry.weight);
                expired.push(entry);
            }
        }
        expired
    }

    /// Detach retained state under the lock; its destructors run after unlock.
    fn clear(&mut self) -> Cleared<K> {
        let entries = std::mem::replace(&mut self.entries, LruCache::unbounded());
        let expiry = std::mem::take(&mut self.expiry);
        self.budget.release(self.weight);
        self.weight = 0;
        (entries, expiry)
    }
}

impl<K> Drop for Inner<K> {
    /// A dropped memo (one an engine owned) returns what it held.
    fn drop(&mut self) {
        self.budget.release(self.weight);
    }
}

struct Shards<K> {
    shards: [Mutex<Inner<K>>; SHARD_COUNT],
}

impl<K: Hash + Eq> Shards<K> {
    fn new(budget: &'static MemoryBudget) -> Self {
        Self {
            shards: std::array::from_fn(|_| {
                Mutex::new(Inner {
                    entries: LruCache::unbounded(),
                    expiry: BTreeSet::new(),
                    weight: 0,
                    budget,
                })
            }),
        }
    }

    fn index_for<Q: Hash + ?Sized>(key: &Q) -> usize {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let hash = hasher.finish();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "masked to SHARD_COUNT - 1 (0..32)"
        )]
        let mixed = ((hash >> 32) ^ hash) as usize;
        mixed & (SHARD_COUNT - 1)
    }

    fn shard_for<Q: Hash + ?Sized>(&self, key: &Q) -> &Mutex<Inner<K>> {
        &self.shards[Self::index_for(key)]
    }
}

/// One memo's entries, whatever its value and metadata types.
struct Entries<K> {
    budget: &'static MemoryBudget,
    inner: OnceLock<Arc<Shards<K>>>,
}

impl<K: Hash + Eq + Ord + Clone + Send + 'static> Entries<K> {
    const fn new(budget: &'static MemoryBudget) -> Self {
        Self {
            budget,
            inner: OnceLock::new(),
        }
    }

    fn shards(&self) -> &Arc<Shards<K>> {
        self.inner.get_or_init(|| {
            let shards = Arc::new(Shards::new(self.budget));
            self.budget.register(Arc::clone(&shards) as Arc<dyn Held>);
            shards
        })
    }

    fn lock_key<Q: Hash + ?Sized>(&self, key: &Q) -> MutexGuard<'_, Inner<K>> {
        self.shards()
            .shard_for(key)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    fn all_unlocked(&self) -> bool {
        self.inner
            .get()
            .is_none_or(|shards| shards.shards.iter().all(|shard| shard.try_lock().is_ok()))
    }

    #[cfg(test)]
    fn shard_for<Q: Hash + ?Sized>(&self, key: &Q) -> &Mutex<Inner<K>> {
        self.shards().shard_for(key)
    }

    /// The unexpired entry for `key`, now the most recently used: its value
    /// and age. `meta` reads its metadata while the entry is locked.
    fn get_at<Q: Hash + Eq + ?Sized>(
        &self,
        key: &Q,
        now: Instant,
        meta: &mut dyn FnMut(&(dyn Any + Send)),
    ) -> Option<(Stored, Duration)>
    where
        K: Borrow<Q>,
    {
        let mut inner = self.lock_key(key);
        if inner
            .entries
            .peek(key)?
            .expires_at
            .is_some_and(|deadline| deadline <= now)
        {
            let expired = inner.remove(key);
            drop(inner);
            drop(expired);
            return None;
        }
        let entry = inner.entries.get_mut(key)?;
        entry.used = next_use();
        meta(&*entry.meta);
        Some((
            Arc::clone(&entry.value),
            now.saturating_duration_since(entry.stored_at),
        ))
    }

    fn touch<Q: Hash + Eq + ?Sized>(&self, key: &Q, ttl: Duration)
    where
        K: Borrow<Q>,
    {
        let now = Instant::now();
        let mut inner = self.lock_key(key);
        let Some((key, mut entry)) = inner.entries.pop_entry(key) else {
            return;
        };
        let was_due = entry.expires_at;
        if let Some(deadline) = was_due {
            inner.expiry.remove(&(deadline, key.clone()));
        }
        entry.stored_at = now;
        entry.expires_at = now.checked_add(ttl);
        entry.used = next_use();
        let due = entry.expires_at;
        if let Some(deadline) = due {
            inner.expiry.insert((deadline, key.clone()));
        }
        inner.entries.put(key, entry);
        drop(inner);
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
        let (expired, replaced, deadline) = {
            let mut inner = shard.lock().unwrap_or_else(PoisonError::into_inner);
            let replaced = inner.remove(&key);
            let now = Instant::now();
            if weight > self.budget.limit()
                || ttl.is_some_and(|ttl| now.saturating_duration_since(stored_at) >= ttl)
            {
                drop(inner);
                drop(replaced);
                return false;
            }
            let expired = inner.expire(now);
            let expires_at = ttl.and_then(|ttl| stored_at.checked_add(ttl));
            if let Some(deadline) = expires_at {
                inner.expiry.insert((deadline, key.clone()));
            }
            inner.weight = inner.weight.saturating_add(weight);
            self.budget.charge(weight);
            inner.entries.put(
                key.clone(),
                Entry {
                    value: Arc::clone(&value),
                    meta,
                    weight,
                    stored_at,
                    expires_at,
                    used: next_use(),
                },
            );
            (expired, replaced, expires_at)
        };
        drop(replaced);
        drop(expired);
        // Outside this memo's lock: reclaiming locks each memo in turn.
        if let Some(deadline) = deadline {
            self.budget.note_deadline(deadline);
        }
        self.budget.reclaim();
        // Reclaim can evict this insertion; a concurrent writer can also
        // replace its key, so key presence alone does not prove retention.
        shard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries
            .peek(&key)
            .is_some_and(|entry| Arc::ptr_eq(&entry.value, &value))
    }

    fn remove<Q: Hash + Eq + ?Sized>(&self, key: &Q)
    where
        K: Borrow<Q>,
    {
        let removed = self.lock_key(key).remove(key);
        drop(removed);
    }

    fn charge<Q: Hash + Eq + ?Sized>(&self, key: &Q, extra: usize) -> bool
    where
        K: Borrow<Q>,
    {
        let mut inner = self.lock_key(key);
        let now = Instant::now();
        let Some(entry) = inner.entries.peek_mut(key) else {
            return false;
        };
        if entry.expires_at.is_some_and(|deadline| deadline <= now)
            || !self.budget.try_charge(extra)
        {
            return false;
        }
        entry.weight += extra;
        inner.weight = inner.weight.saturating_add(extra);
        true
    }

    fn clear(&self) {
        let Some(shards) = self.inner.get() else {
            return;
        };
        for shard in &shards.shards {
            let removed = shard.lock().unwrap_or_else(PoisonError::into_inner).clear();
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
            .map(|shard| {
                shard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .entries
                    .len()
            })
            .sum()
    }

    fn contents(&self) -> (Vec<K>, usize) {
        let Some(shards) = self.inner.get() else {
            return (Vec::new(), 0);
        };
        let mut keyed = Vec::new();
        let mut total_weight = 0usize;
        for shard in &shards.shards {
            let inner = shard.lock().unwrap_or_else(PoisonError::into_inner);
            total_weight = total_weight.saturating_add(inner.weight);
            keyed.extend(
                inner
                    .entries
                    .iter()
                    .map(|(key, entry)| (entry.used, key.clone())),
            );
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
        Self {
            entries: Entries::new(budget),
            types: PhantomData,
        }
    }

    /// Maximum byte weight [`Self`]'s shared [`MemoryBudget`] can retain.
    pub fn budget_limit(&self) -> usize {
        self.entries.budget.limit()
    }

    /// The unexpired entry for `key`, now the most recently used.
    pub fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<Hit<V, M>>
    where
        K: Borrow<Q>,
    {
        self.get_at(key, Instant::now())
    }

    fn get_at<Q: Hash + Eq + ?Sized>(&self, key: &Q, now: Instant) -> Option<Hit<V, M>>
    where
        K: Borrow<Q>,
    {
        let mut meta = None;
        let (value, age) = self.entries.get_at(key, now, &mut |stored| {
            meta = stored.downcast_ref::<M>().cloned();
        })?;
        // Only this memo stores into its entries, so both are always its own
        // types; a mismatch would read as a miss.
        Some(Hit {
            value: value.downcast().ok()?,
            meta: meta?,
            age,
        })
    }

    /// Restart the lifetime of `key`'s entry: its age counts from now and it
    /// expires `ttl` from now. A missing entry is left alone.
    pub fn touch<Q: Hash + Eq + ?Sized>(&self, key: &Q, ttl: Duration)
    where
        K: Borrow<Q>,
    {
        self.entries.touch(key, ttl);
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
    /// expired entries go first, and the budget's least recently used entries
    /// across its memos until it holds. Returns the value and whether it was
    /// kept: one heavier than the whole budget, or already expired, is
    /// returned to its caller without displacing anything (an entry it
    /// replaces is still dropped).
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
    pub fn charge<Q: Hash + Eq + ?Sized>(&self, key: &Q, extra: usize) -> bool
    where
        K: Borrow<Q>,
    {
        self.entries.charge(key, extra)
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
            let removed = shard.lock().unwrap_or_else(PoisonError::into_inner).clear();
            drop(removed);
        }
    }

    fn oldest(&self) -> Option<u64> {
        self.shards
            .iter()
            .filter_map(|shard| {
                let inner = shard.lock().unwrap_or_else(PoisonError::into_inner);
                inner.entries.peek_lru().map(|(_, entry)| entry.used)
            })
            .min()
    }

    fn evict_oldest(&self, used: u64) -> bool {
        for shard in &self.shards {
            let mut inner = shard.lock().unwrap_or_else(PoisonError::into_inner);
            if inner
                .entries
                .peek_lru()
                .is_none_or(|(_, entry)| entry.used != used)
            {
                continue;
            }
            let Some((key, entry)) = inner.entries.pop_lru() else {
                continue;
            };
            inner.forget(&key, &entry);
            drop(inner);
            drop((key, entry));
            return true;
        }
        false
    }

    fn sweep(&self, now: Instant) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for shard in &self.shards {
            let (expired, next) = {
                let mut inner = shard.lock().unwrap_or_else(PoisonError::into_inner);
                let expired = inner.expire(now);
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
