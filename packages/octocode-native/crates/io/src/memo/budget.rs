//! The bytes a group of memos may hold together, the oldest-first eviction
//! across them that keeps it, and the sweep that releases what expired while
//! nothing calls them.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Instant;

/// The least time between two sweeps, so entries coming due one by one wake
/// the process once. Only memory waits this long: a read refuses an expired
/// entry at its exact deadline.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Coalescing cadence for background expired-memo reclamation; reads still enforce exact expiry"
    )
)]
const SWEEP_SPACING: std::time::Duration = std::time::Duration::from_secs(30);

/// One memo's entries as its budget reaches them.
pub(super) trait Held: Send + Sync {
    fn clear(&self);
    /// The use stamp of its next eviction candidate.
    fn oldest(&self) -> Option<u64>;
    /// Step eviction on shards whose candidate stamp is at most `used`;
    /// whether at least one entry was freed.
    fn evict_oldest(&self, used: u64) -> bool;
    /// Drop every entry whose deadline has passed at `now`; the next deadline.
    fn sweep(&self, now: Instant) -> Option<Instant>;
}

/// Stores and reads, in order, across every memo: comparing two memos'
/// eviction candidates finds the older.
static USES: AtomicU64 = AtomicU64::new(0);

pub(super) fn next_use() -> u64 {
    USES.fetch_add(1, Ordering::Relaxed)
}

/// The bytes every memo built on it may hold together. `limit` is read
/// once, on first use, so a budget derived from the host is a `static`.
pub struct MemoryBudget {
    limit: fn() -> usize,
    resolved: OnceLock<usize>,
    used: AtomicUsize,
    /// The part of `used` that live [`Reservation`]s and active
    /// [`PinnedShared`] readers hold: what no eviction can free, so a grow fits
    /// only while this stays within the limit.
    reserved: AtomicUsize,
    memos: Mutex<Vec<Weak<dyn Held>>>,
    sweeper: OnceLock<Sweeper>,
}

/// A point-in-time split of what a [`MemoryBudget`] has charged. The two byte
/// fields never overlap: `retained_cache_bytes + pinned_or_reserved_bytes` is
/// [`MemoryBudget::used`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetAccounting {
    /// The most bytes the budget holds.
    pub limit_bytes: usize,
    /// Memo entries and idle [`SharedCharge`]s: eviction can free them.
    pub retained_cache_bytes: usize,
    /// Live [`Reservation`]s and pinned [`SharedCharge`]s: no eviction frees
    /// them.
    pub pinned_or_reserved_bytes: usize,
}

/// What the sweeping thread sleeps on. Its lock is never held while entering
/// a memo, and a memo notes a deadline only after releasing its own.
struct Sweeper {
    /// The earliest deadline it knows of; `None` sleeps until one is noted.
    next: Mutex<Option<Instant>>,
    noted: Condvar,
}

impl Sweeper {
    fn next(&self) -> MutexGuard<'_, Option<Instant>> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wake the thread only for a deadline earlier than the one it sleeps on;
    /// a later one is found when that one comes.
    fn note(&self, deadline: Instant) {
        let mut next = self.next();
        if next.is_none_or(|next| deadline < next) {
            *next = Some(deadline);
            self.noted.notify_one();
        }
    }
}

impl MemoryBudget {
    pub const fn new(limit: fn() -> usize) -> Self {
        Self {
            limit,
            resolved: OnceLock::new(),
            used: AtomicUsize::new(0),
            reserved: AtomicUsize::new(0),
            memos: Mutex::new(Vec::new()),
            sweeper: OnceLock::new(),
        }
    }

    /// The bytes its memos may hold together; also the largest value one
    /// of them keeps.
    pub fn limit(&self) -> usize {
        *self.resolved.get_or_init(self.limit)
    }

    /// The bytes its memos hold now.
    pub fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }

    /// The bytes pinned against eviction now by active [`Reservation`]s and
    /// [`PinnedShared`] borrowers.
    pub fn reserved(&self) -> usize {
        self.reserved.load(Ordering::Acquire)
    }

    /// The two kinds of credit now charged, in separate fields: evictable
    /// retained cache bytes and non-evictable pinned or reserved bytes.
    pub fn accounting(&self) -> BudgetAccounting {
        let reserved = self.reserved();
        let used = self.used();
        BudgetAccounting {
            limit_bytes: self.limit(),
            retained_cache_bytes: used.saturating_sub(reserved),
            pinned_or_reserved_bytes: reserved,
        }
    }

    /// Drop every entry of every live memo built on it. Callers must quiesce
    /// tool execution first; values already borrowed by a caller stay valid.
    pub fn clear(&self) {
        for memo in self.live() {
            memo.clear();
        }
    }

    pub(super) fn register(&self, memo: Arc<dyn Held>) {
        let mut memos = self.memos.lock().unwrap_or_else(PoisonError::into_inner);
        memos.retain(|memo| memo.strong_count() != 0);
        memos.push(Arc::downgrade(&memo));
    }

    pub(super) fn charge(&self, bytes: usize) {
        self.used.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Admit bytes only when they fit without eviction. The check and charge
    /// are one atomic update, including charges made by different memos.
    pub(super) fn try_charge(&self, bytes: usize) -> bool {
        let limit = self.limit();
        self.used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|total| *total <= limit)
            })
            .is_ok()
    }

    pub(super) fn release(&self, bytes: usize) {
        // Saturating: a release never underflows a concurrent charge's view.
        let _ = self
            .used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                Some(used.saturating_sub(bytes))
            });
    }

    /// Hold `bytes` of transient work (a scan's result vector) against the
    /// budget until the returned [`Reservation`] drops, evicting memo entries
    /// oldest first to make room. `None` when the bytes cannot fit even with
    /// every memo emptied: the caller stops its work instead of allocating
    /// past the budget.
    pub fn reserve(&self, bytes: usize) -> Option<Reservation<'_>> {
        let mut held = Reservation {
            budget: self,
            bytes: 0,
        };
        held.grow(bytes).then_some(held)
    }

    /// Reserve `bytes` for a shared cached allocation ([`SharedCharge`]),
    /// evicting idle memo entries to make room and leaving `reserved == 0`
    /// while no active [`PinnedShared`] borrower holds it.
    pub fn reserve_shared(&'static self, bytes: usize) -> Option<SharedCharge> {
        self.reserve(bytes).map(Reservation::into_shared_charge)
    }

    /// Evict the least recently used entry across its memos until they fit.
    /// Each memo is locked alone, and never while its caller holds one.
    pub(super) fn reclaim(&self) {
        if self.used() > self.limit() {
            self.sweep(Instant::now());
        }
        while self.used() > self.limit() {
            let oldest = self
                .live()
                .into_iter()
                .filter_map(|memo| memo.oldest().map(|used| (used, memo)))
                .min_by_key(|(used, _)| *used);
            let Some((used, memo)) = oldest else {
                return;
            };
            // A memo that changed meanwhile is compared again.
            memo.evict_oldest(used);
        }
    }

    /// Release expired entries from now on with no call on their memos, for a
    /// process that stays up: it spends one sleeping thread, woken only when
    /// an entry can be due, never while no entry has a deadline. Without this
    /// (a one-shot call) an entry leaves on a read of its key, the next
    /// insertion into its memo, or the budget. The thread never delays exit.
    pub fn sweep_expired_while_running(&'static self) {
        let mut first = false;
        let sweeper = self.sweeper.get_or_init(|| {
            first = true;
            Sweeper {
                next: Mutex::new(None),
                noted: Condvar::new(),
            }
        });
        if !first {
            return;
        }
        if let Some(deadline) = self.sweep(Instant::now()) {
            sweeper.note(deadline);
        }
        // A thread refused leaves memos as a one-shot call has them.
        let _ = std::thread::Builder::new()
            .name("octocode-memo-sweep".into())
            .spawn(move || self.sweep_when_due(sweeper));
    }

    fn sweep_when_due(&self, sweeper: &Sweeper) -> ! {
        let mut earliest = Instant::now();
        let mut next = sweeper.next();
        loop {
            let Some(deadline) = *next else {
                next = sweeper
                    .noted
                    .wait(next)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let now = Instant::now();
            let at = deadline.max(earliest);
            if now < at {
                next = sweeper
                    .noted
                    .wait_timeout(next, at - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            }
            // Cleared first: a deadline noted from here on is an entry this
            // sweep may miss, and it stays noted.
            *next = None;
            drop(next);
            let due = self.sweep(now);
            earliest = now + SWEEP_SPACING;
            if let Some(due) = due {
                sweeper.note(due);
            }
            next = sweeper.next();
        }
    }

    /// Drop what expired at `now` in every memo; the next deadline among them.
    pub(super) fn sweep(&self, now: Instant) -> Option<Instant> {
        self.live()
            .into_iter()
            .filter_map(|memo| memo.sweep(now))
            .min()
    }

    /// An entry now expires at `deadline`.
    pub(super) fn note_deadline(&self, deadline: Instant) {
        if let Some(sweeper) = self.sweeper.get() {
            sweeper.note(deadline);
        }
    }

    /// The memos still alive; the list's lock is released before any is entered.
    fn live(&self) -> Vec<Arc<dyn Held>> {
        self.memos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }
}

/// Bytes of transient work held against a [`MemoryBudget`], returned when it
/// drops. Memos give way to it; it never gives way to a memo.
pub struct Reservation<'a> {
    budget: &'a MemoryBudget,
    bytes: usize,
}

impl std::fmt::Debug for Reservation<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reservation")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl Reservation<'_> {
    /// Hold `more` bytes further; `false` (holding nothing more) when they
    /// cannot fit within the budget's limit even with every memo emptied.
    pub fn grow(&mut self, more: usize) -> bool {
        let limit = self.budget.limit();
        // Checked and counted in one step, before any eviction: concurrent
        // grows are admitted against each other's bytes, a grow that cannot
        // fit evicts nothing, and one that can always fits once memos give way.
        let admitted = self
            .budget
            .reserved
            .try_update(Ordering::AcqRel, Ordering::Acquire, |reserved| {
                reserved.checked_add(more).filter(|total| *total <= limit)
            })
            .is_ok();
        if !admitted {
            return false;
        }
        self.budget.charge(more);
        // Reservations alone fit the limit (checked above), so once the memos
        // give way this grow fits. Bytes a concurrent insert charges after
        // the reclaim are that insert's own to reclaim: never a reason to
        // refuse a grow that fits.
        self.budget.reclaim();
        self.bytes += more;
        true
    }

    /// Give back `bytes` of what it holds (at most all of it), for memory the
    /// work no longer holds.
    pub fn shrink(&mut self, bytes: usize) {
        let bytes = bytes.min(self.bytes);
        self.bytes -= bytes;
        self.budget.release(bytes);
        self.budget.reserved.fetch_sub(bytes, Ordering::AcqRel);
    }

    /// The bytes it holds now.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Reservation<'static> {
    /// Convert this reservation into an idle [`SharedCharge`]: `bytes` remain
    /// accounted once in `budget.used` until [`SharedCharge`] drops, while
    /// `budget.reserved` returns to `0` until pinned by an active reader.
    pub fn into_shared_charge(mut self) -> SharedCharge {
        let budget = self.budget;
        let bytes = self.bytes;
        self.bytes = 0;
        if bytes > 0 {
            budget.reserved.fetch_sub(bytes, Ordering::AcqRel);
        }
        SharedCharge {
            budget,
            bytes,
            active_readers: parking_lot::Mutex::new(0),
        }
    }

    /// Convert this reservation into an already-pinned [`PinnedShared`]:
    /// `bytes` remain continuously accounted in both `budget.used` and
    /// `budget.reserved` (`active_readers == 1`) with no unpinned gap.
    pub fn into_pinned_shared<T>(
        mut self,
        make: impl FnOnce(SharedCharge) -> T,
        get_charge: fn(&T) -> &SharedCharge,
    ) -> PinnedShared<T> {
        let budget = self.budget;
        let bytes = self.bytes;
        self.bytes = 0;
        let owner = Arc::new(make(SharedCharge {
            budget,
            bytes,
            active_readers: parking_lot::Mutex::new(1),
        }));
        PinnedShared { owner, get_charge }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.shrink(self.bytes);
    }
}

/// Single-charge byte accounting for a shared `Arc`-owned cached allocation.
///
/// Holds `1x` `bytes` in `budget.used` for the lifetime of the value, while
/// adding `bytes` to `budget.reserved` only while at least one [`PinnedShared`]
/// borrower is active (`active_readers > 0`) so idle entries can be evicted by
/// [`MemoryBudget::reclaim`].
pub struct SharedCharge {
    budget: &'static MemoryBudget,
    bytes: usize,
    active_readers: parking_lot::Mutex<usize>,
}

impl std::fmt::Debug for SharedCharge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedCharge")
            .field("bytes", &self.bytes)
            .field("pinned", &self.is_pinned())
            .finish_non_exhaustive()
    }
}

impl SharedCharge {
    /// Bytes held in `budget.used` for this shared allocation's lifetime.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Whether at least one active [`PinnedShared`] reader pins `bytes` in
    /// `budget.reserved`.
    pub fn is_pinned(&self) -> bool {
        *self.active_readers.lock() > 0
    }

    /// Pin `owner`'s [`SharedCharge`] for an active reader when its bytes fit
    /// within `budget.limit()` alongside concurrent reservations. Returns
    /// `None` if `0 -> 1` reader activation would exceed `budget.limit()`.
    pub fn try_pin<T>(owner: &Arc<T>, get_charge: fn(&T) -> &Self) -> Option<PinnedShared<T>> {
        let charge = get_charge(owner.as_ref());
        let mut readers = charge.active_readers.lock();
        if *readers == 0 && charge.bytes > 0 {
            let limit = charge.budget.limit();
            charge
                .budget
                .reserved
                .try_update(Ordering::AcqRel, Ordering::Acquire, |reserved| {
                    reserved
                        .checked_add(charge.bytes)
                        .filter(|total| *total <= limit)
                })
                .ok()?;
        }
        *readers += 1;
        drop(readers);
        Some(PinnedShared {
            owner: Arc::clone(owner),
            get_charge,
        })
    }

    /// Pin `owner`'s [`SharedCharge`] for an active reader, adding `bytes` to
    /// `budget.reserved` on `0 -> 1` and releasing on `1 -> 0` when dropped.
    pub fn pin<T>(owner: &Arc<T>, get_charge: fn(&T) -> &Self) -> PinnedShared<T> {
        let charge = get_charge(owner.as_ref());
        let mut readers = charge.active_readers.lock();
        if *readers == 0 && charge.bytes > 0 {
            charge
                .budget
                .reserved
                .fetch_add(charge.bytes, Ordering::AcqRel);
        }
        *readers += 1;
        drop(readers);
        PinnedShared {
            owner: Arc::clone(owner),
            get_charge,
        }
    }
}

impl Drop for SharedCharge {
    fn drop(&mut self) {
        if self.bytes > 0 {
            if *self.active_readers.get_mut() > 0 {
                self.budget.reserved.fetch_sub(self.bytes, Ordering::AcqRel);
            }
            self.budget.release(self.bytes);
        }
    }
}

/// A value that owns the budget credit of its allocation. Shared as
/// `Arc<Charged<T>>`, the credit lives until the last owner drops, on any
/// thread and also while unwinding.
pub struct Charged<T> {
    value: T,
    charge: SharedCharge,
}

impl<T> Charged<T> {
    /// Own `value` together with the credit that accounts for it.
    pub fn new(value: T, charge: SharedCharge) -> Self {
        Self { value, charge }
    }

    /// Reserve `bytes` against `budget` (evicting idle entries) and own
    /// `value` with that credit; `None` when the bytes cannot fit.
    pub fn reserve(budget: &'static MemoryBudget, bytes: usize, value: T) -> Option<Self> {
        budget
            .reserve_shared(bytes)
            .map(|charge| Self::new(value, charge))
    }

    /// The credit this value owns.
    pub fn charge(&self) -> &SharedCharge {
        &self.charge
    }
}

impl<T> std::ops::Deref for Charged<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> std::fmt::Debug for Charged<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Charged")
            .field("charge", &self.charge)
            .finish_non_exhaustive()
    }
}

/// Active reader borrow guard keeping an `Arc<T>` alive and its
/// [`SharedCharge`] pinned in `budget.reserved`.
pub struct PinnedShared<T> {
    owner: Arc<T>,
    get_charge: fn(&T) -> &SharedCharge,
}

impl<T> std::fmt::Debug for PinnedShared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PinnedShared")
            .field("bytes", &self.charge().bytes())
            .finish_non_exhaustive()
    }
}

impl<T> PinnedShared<T> {
    /// Underlying [`SharedCharge`] pinned by this guard.
    pub fn charge(&self) -> &SharedCharge {
        (self.get_charge)(self.owner.as_ref())
    }

    /// Shared owner `Arc<T>` guarded by this pin.
    pub fn arc(&self) -> &Arc<T> {
        &self.owner
    }
}

impl<T> Clone for PinnedShared<T> {
    fn clone(&self) -> Self {
        SharedCharge::pin(&self.owner, self.get_charge)
    }
}

impl<T> std::ops::Deref for PinnedShared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.owner.as_ref()
    }
}

impl<T> Drop for PinnedShared<T> {
    fn drop(&mut self) {
        let charge = (self.get_charge)(self.owner.as_ref());
        let mut readers = charge.active_readers.lock();
        *readers = readers.saturating_sub(1);
        if *readers == 0 && charge.bytes > 0 {
            charge
                .budget
                .reserved
                .fetch_sub(charge.bytes, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
mod tests;
