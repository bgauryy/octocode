//! The bytes every in-process store holds together.
use octocode_io::memo::MemoryBudget;
use std::time::Duration;

/// The bytes every in-process store holds together: each tool's page memo, the
/// memory tier of every disk store, and what the LSP discovery keeps. Past it
/// the least recently used entries of all of them go first, and a value larger
/// than all of it is not kept.
pub static MEMORY: MemoryBudget = MemoryBudget::new(memory_budget);

/// How long a kept entry stays once nothing reads it, for a memo whose value
/// can be worked out again: a read restarts it.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Idle TTL for recomputable in-memory memo entries, not a request or scan work limit"
    )
)]
pub const IDLE: Duration = Duration::from_secs(600);

/// The budget when the host's memory cannot be read. A known host always
/// uses its proportional share, even when that is smaller than this default.
pub const DEFAULT_MEMORY_BUDGET: usize = 512 * 1024 * 1024;
/// The budget's ceiling: retained continuation state is a convenience, so a
/// large host keeps most of its memory for language servers and its users.
pub const MAX_MEMORY_BUDGET: usize = 2 * 1024 * 1024 * 1024;

fn memory_budget() -> usize {
    memory_budget_for(crate::host::memory_mb())
}

/// An eighth of `host_mb` MiB, at most [`MAX_MEMORY_BUDGET`];
/// [`DEFAULT_MEMORY_BUDGET`] when the host's memory is unknown.
#[must_use]
pub fn memory_budget_for(host_mb: Option<u64>) -> usize {
    host_mb.map_or(DEFAULT_MEMORY_BUDGET, |mb| {
        usize::try_from(mb.saturating_mul(1024 * 1024) / 8)
            .unwrap_or(usize::MAX)
            .min(MAX_MEMORY_BUDGET)
    })
}

/// The bytes the workers of one process hold at once for work that needs a
/// whole file in memory (a judge's text, a line longer than the line
/// buffer): what is admitted never passes the documented memory budget,
/// however many workers run and however large their files are.
pub static WHOLE_FILES: ByteAdmission =
    ByteAdmission::new_coordinated(whole_files_limit, &PROCESS_MEMORY);

/// Root process-wide memory admission coordinator spanning retained caches
/// ([`MEMORY`]), whole-file reads ([`WHOLE_FILES`]), batch file shares
/// (`LocalFetchBatchShare`), and graph scan/snapshot buffers (`ScanMemory`,
/// `SnapshotReads`).
///
/// Active reservations evict idle [`MEMORY`] entries before refusing admission
/// so transient working sets reclaim cached data instead of stacking on top of
/// it.
pub static PROCESS_MEMORY: ProcessMemoryEnvelope =
    ProcessMemoryEnvelope::new(process_memory_limit, &MEMORY);

fn process_memory_limit() -> usize {
    MEMORY.limit().saturating_mul(2).max(1)
}

/// Point-in-time breakdown of [`ProcessMemoryEnvelope`] accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessMemoryAccounting {
    pub limit_bytes: usize,
    pub active_bytes: usize,
    pub whole_files_bytes: usize,
    pub retained_cache_bytes: usize,
    pub pinned_or_reserved_bytes: usize,
}

/// Shared root admission coordinator for in-process memory budgets.
pub struct ProcessMemoryEnvelope {
    limit: fn() -> usize,
    budget: &'static MemoryBudget,
    state: std::sync::Mutex<ProcessCharges>,
    freed: std::sync::Condvar,
}

struct ProcessCharges {
    active: usize,
    files: usize,
    // The part of active + files that borrows memo capacity. Keep the
    // reservation until release, so a refill or a new pin cannot reclaim it.
    overlap: octocode_io::memo::CapacityLoan<'static>,
}

impl ProcessMemoryEnvelope {
    pub const fn new(limit: fn() -> usize, budget: &'static MemoryBudget) -> Self {
        Self {
            limit,
            budget,
            state: std::sync::Mutex::new(ProcessCharges {
                active: 0,
                files: 0,
                overlap: budget.capacity_loan(),
            }),
            freed: std::sync::Condvar::new(),
        }
    }

    fn charges(&self) -> std::sync::MutexGuard<'_, ProcessCharges> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[must_use]
    pub fn limit(&self) -> usize {
        (self.limit)().max(1)
    }

    #[must_use]
    pub fn active_bytes(&self) -> usize {
        self.charges().active
    }

    #[must_use]
    pub fn accounting(&self) -> ProcessMemoryAccounting {
        let state = self.charges();
        let retained = self.budget.accounting();
        ProcessMemoryAccounting {
            limit_bytes: self.limit(),
            active_bytes: state.active,
            whole_files_bytes: state.files,
            retained_cache_bytes: retained.retained_cache_bytes,
            pinned_or_reserved_bytes: retained.pinned_or_reserved_bytes,
        }
    }

    #[must_use]
    pub fn try_reserve(&self, bytes: usize) -> Option<ProcessMemoryGuard<'_>> {
        self.try_grow(bytes).then(|| ProcessMemoryGuard {
            envelope: self,
            bytes,
        })
    }

    // Both producers decide under one lock. The budget's atomic reservation
    // also orders them against pins and reservations made directly on MEMORY.
    // Reclamation can drop arbitrary values, so it runs after BOTH locks.
    fn charge(&self, active: usize, files: usize) -> bool {
        let mut state = self.charges();
        let limit = self.limit();
        let Some(total) = (state.active + state.files)
            .checked_add(active)
            .and_then(|sum| sum.checked_add(files))
            .filter(|sum| *sum <= limit)
        else {
            return false;
        };
        let overlap = self.budget.limit().saturating_sub(limit - total);
        if !state.overlap.resize(overlap) {
            return false;
        }
        state.active += active;
        state.files += files;
        true
    }

    fn try_grow(&self, more: usize) -> bool {
        if !self.charge(more, 0) {
            return false;
        }
        self.budget.reclaim();
        true
    }

    fn release(&self, active: usize, files: usize) {
        let mut state = self.charges();
        state.active -= active;
        state.files -= files;
        let overlap = self
            .budget
            .limit()
            .saturating_sub(self.limit() - (state.active + state.files));
        let shrunk = state.overlap.resize(overlap);
        debug_assert!(shrunk, "returning capacity always fits");
        drop(state);
        self.freed.notify_all();
    }
}

/// RAII reservation of bytes against a [`ProcessMemoryEnvelope`].
/// Automatically releases its reserved bytes on drop (including panic unwind).
#[must_use = "reserved process memory is released immediately if the guard is dropped"]
pub struct ProcessMemoryGuard<'a> {
    envelope: &'a ProcessMemoryEnvelope,
    bytes: usize,
}

impl std::fmt::Debug for ProcessMemoryGuard<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessMemoryGuard")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl ProcessMemoryGuard<'_> {
    /// Bytes currently reserved by this guard.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Try to grow this reservation by `more` bytes, evicting retained caches
    /// before refusing. Leaves the reservation unchanged on failure.
    #[must_use]
    pub fn try_grow(&mut self, more: usize) -> bool {
        if self.envelope.try_grow(more) {
            self.bytes = self.bytes.saturating_add(more);
            true
        } else {
            false
        }
    }

    /// Release `bytes` (clamped to [`Self::bytes`]) back to the envelope.
    pub fn shrink(&mut self, bytes: usize) {
        let release = bytes.min(self.bytes);
        if release > 0 {
            self.bytes -= release;
            self.envelope.release(release, 0);
        }
    }

    /// Shrink this reservation down to `target` bytes (no-op if `target >= self.bytes()`).
    pub fn shrink_to(&mut self, target: usize) {
        let release = self.bytes.saturating_sub(target);
        self.shrink(release);
    }
}

impl Drop for ProcessMemoryGuard<'_> {
    fn drop(&mut self) {
        if self.bytes > 0 {
            self.envelope.release(self.bytes, 0);
            self.bytes = 0;
        }
    }
}

/// Reserve `bytes` against the global [`PROCESS_MEMORY`] envelope, evicting
/// retained [`MEMORY`] cache entries before refusing.
#[must_use]
pub fn try_reserve_process_bytes(bytes: usize) -> Option<ProcessMemoryGuard<'static>> {
    PROCESS_MEMORY.try_reserve(bytes)
}

fn whole_files_limit() -> usize {
    #[cfg(test)]
    if let Some(limit) = test_limit::get() {
        return limit;
    }
    MEMORY.limit()
}

/// A gate that admits work by the bytes it will hold. A request waits while
/// the bytes admitted plus its own would pass the limit; a request larger than
/// the limit is clamped to it, so that work runs alone and is never refused.
/// Requests that wait are served in arrival order, so a large one is not
/// starved by small ones that keep arriving.
pub struct ByteAdmission {
    limit: fn() -> usize,
    envelope: Option<&'static ProcessMemoryEnvelope>,
    state: std::sync::Mutex<Admitted>,
    freed: std::sync::Condvar,
    #[cfg(test)]
    peak: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    reliefs: std::sync::atomic::AtomicUsize,
    /// The thread that took each live ticket, one entry per ticket.
    #[cfg(test)]
    holders: std::sync::Mutex<Vec<std::thread::ThreadId>>,
}

struct Admitted {
    /// Bytes admitted and live: what the limit bounds.
    used: usize,
    /// Bytes requested by the live tickets; above `used` while an oversized
    /// request runs clamped.
    requested_used: usize,
    /// Admissions whose request passed the limit, ever.
    oversized_count: u64,
    /// Requested bytes beyond the limit that those admissions were clamped
    /// out of, ever.
    oversized_clamped_bytes: u64,
    /// The waiting requests, oldest first, by the number each was given.
    queue: std::collections::VecDeque<u64>,
    next: u64,
    /// Bytes of whole-file admissions released since freed memory was last given back to the system.
    since_relief: usize,
}

/// A [`ByteAdmission`]'s counters at one moment. Live fields return to `0`
/// when every ticket drops; the oversized fields only grow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionAccounting {
    pub limit_bytes: usize,
    /// Non-evictable bytes of live tickets, clamped to the limit.
    pub in_flight_admitted_bytes: usize,
    /// Bytes the live tickets asked for, before clamping.
    pub in_flight_requested_bytes: usize,
    /// Admissions whose request passed the limit.
    pub oversized_admissions: u64,
    /// Requested bytes beyond the limit across those admissions.
    pub oversized_clamped_bytes: u64,
}

/// The two memory scopes side by side: evictable retained memo cache and
/// pinned credits ([`MEMORY`]), and in-flight whole-file admissions
/// ([`WHOLE_FILES`]). Neither's bytes are counted in the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryScopes {
    pub retained: octocode_io::memo::BudgetAccounting,
    pub whole_files: AdmissionAccounting,
}

/// [`MemoryScopes`] now.
#[must_use]
pub fn memory_scopes() -> MemoryScopes {
    MemoryScopes {
        retained: MEMORY.accounting(),
        whole_files: WHOLE_FILES.accounting(),
    }
}

/// A value that owns its [`WHOLE_FILES`]-style admission. As
/// `Arc<AdmittedLease<T>>` the bytes stay admitted until the last owner
/// drops, on any thread and also while unwinding.
pub struct AdmittedLease<T> {
    value: T,
    ticket: Ticket<'static>,
}

impl<T> AdmittedLease<T> {
    /// Own `value` for as long as `ticket` holds its bytes.
    pub fn new(ticket: Ticket<'static>, value: T) -> Self {
        Self { value, ticket }
    }

    /// The admission this value owns.
    pub fn ticket(&self) -> &Ticket<'static> {
        &self.ticket
    }
}

impl<T> std::ops::Deref for AdmittedLease<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

/// Bytes admitted; they are released when it is dropped.
pub struct Ticket<'a> {
    gate: &'a ByteAdmission,
    bytes: usize,
    requested: usize,
    admitted: usize,
    counts_for_relief: bool,
    #[cfg(test)]
    owner: std::thread::ThreadId,
}

/// How often a waiting request looks at whether its search was stopped.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "a polling granularity for noticing a cancel, not a work budget: the request's own deadline still bounds the wait"
    )
)]
const WAIT_SLICE: Duration = Duration::from_millis(25);

impl ByteAdmission {
    pub const fn new(limit: fn() -> usize) -> Self {
        Self::new_with_envelope(limit, None)
    }

    const fn new_coordinated(
        limit: fn() -> usize,
        envelope: &'static ProcessMemoryEnvelope,
    ) -> Self {
        Self::new_with_envelope(limit, Some(envelope))
    }

    const fn new_with_envelope(
        limit: fn() -> usize,
        envelope: Option<&'static ProcessMemoryEnvelope>,
    ) -> Self {
        Self {
            limit,
            envelope,
            state: std::sync::Mutex::new(Admitted {
                used: 0,
                requested_used: 0,
                oversized_count: 0,
                oversized_clamped_bytes: 0,
                queue: std::collections::VecDeque::new(),
                next: 0,
                since_relief: 0,
            }),
            freed: std::sync::Condvar::new(),
            #[cfg(test)]
            peak: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            reliefs: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            holders: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn wakeups(&self) -> &std::sync::Condvar {
        self.envelope.map_or(&self.freed, |root| &root.freed)
    }

    fn fits(&self, state: &Admitted, bytes: usize, limit: usize) -> bool {
        bytes <= limit.saturating_sub(state.used)
            && self.envelope.is_none_or(|root| root.charge(0, bytes))
    }

    /// Wait until `bytes` may be held, then admit them. `None` when
    /// `halted()` turned true while waiting: the search was stopped, so
    /// nothing is read.
    pub fn acquire(&self, bytes: usize, halted: &dyn Fn() -> bool) -> Option<Ticket<'_>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let limit = self.limit();
        let effective = bytes.min(limit);
        if state.queue.is_empty() && self.fits(&state, effective, limit) {
            let ticket = self.admit(&mut state, bytes, effective);
            drop(state);
            if let Some(envelope) = self.envelope {
                envelope.budget.reclaim();
            }
            return Some(ticket);
        }
        let turn = state.next;
        state.next += 1;
        state.queue.push_back(turn);
        #[cfg(test)]
        let _waiting = WaitMark::set(self.held_by_this_thread() > 0);
        loop {
            let limit = self.limit();
            let effective = bytes.min(limit);
            if state.queue.front() == Some(&turn) && self.fits(&state, effective, limit) {
                state.queue.pop_front();
                let ticket = self.admit(&mut state, bytes, effective);
                // The next in line may fit beside this one.
                self.wakeups().notify_all();
                drop(state);
                if let Some(envelope) = self.envelope {
                    envelope.budget.reclaim();
                }
                return Some(ticket);
            }
            if halted() {
                state.queue.retain(|queued| *queued != turn);
                self.wakeups().notify_all();
                return None;
            }
            state = self
                .wakeups()
                .wait_timeout(state, WAIT_SLICE)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    #[cfg(test)]
    pub(crate) fn notify_limit_changed(&self) {
        let _state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.wakeups().notify_all();
    }

    /// The most bytes admitted at once.
    #[must_use]
    pub fn limit(&self) -> usize {
        (self.limit)().max(1)
    }

    /// The gate's live and cumulative byte counters, read together.
    #[must_use]
    pub fn accounting(&self) -> AdmissionAccounting {
        let limit_bytes = self.limit();
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        AdmissionAccounting {
            limit_bytes,
            in_flight_admitted_bytes: state.used,
            in_flight_requested_bytes: state.requested_used,
            oversized_admissions: state.oversized_count,
            oversized_clamped_bytes: state.oversized_clamped_bytes,
        }
    }

    fn admit(&self, state: &mut Admitted, requested: usize, bytes: usize) -> Ticket<'_> {
        state.used += bytes;
        state.requested_used = state.requested_used.saturating_add(requested);
        if requested > bytes {
            state.oversized_count = state.oversized_count.saturating_add(1);
            state.oversized_clamped_bytes = state
                .oversized_clamped_bytes
                .saturating_add(crate::num::saturating_u64(requested - bytes));
        }
        #[cfg(test)]
        self.peak
            .fetch_max(state.used, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        let owner = std::thread::current().id();
        #[cfg(test)]
        self.holders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(owner);
        Ticket {
            gate: self,
            bytes,
            requested,
            admitted: bytes,
            counts_for_relief: true,
            #[cfg(test)]
            owner,
        }
    }

    /// Whether the calling thread is waiting in [`Self::acquire`] while it
    /// holds a ticket of the same gate; read from the stop check the wait
    /// polls. Under a sub-file limit every ticket is clamped to the whole
    /// limit, so that wait can never be admitted.
    #[cfg(test)]
    pub(crate) fn waiting_while_holding() -> bool {
        WAITING_WHILE_HOLDING.with(std::cell::Cell::get)
    }

    #[cfg(test)]
    fn held_by_this_thread(&self) -> usize {
        let this = std::thread::current().id();
        self.holders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|owner| **owner == this)
            .count()
    }

    /// The most bytes admitted at once since the last reset.
    #[cfg(test)]
    pub(crate) fn peak(&self) -> usize {
        self.peak.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn reset_peak(&self) {
        self.peak.store(0, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn reliefs(&self) -> usize {
        self.reliefs.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Ticket<'_> {
    /// The bytes the request asked for, which may pass the limit.
    #[must_use]
    pub fn requested_bytes(&self) -> usize {
        self.requested
    }

    /// The bytes held now against the limit: the request, clamped to the
    /// limit, less what [`Self::shrink_to`] gave back.
    #[must_use]
    pub fn admitted_bytes(&self) -> usize {
        self.bytes
    }

    /// Keep only `bytes` of what was admitted (no more than it holds): the
    /// rest is released to the requests that wait.
    pub fn shrink_to(&mut self, bytes: usize) {
        let release = self.bytes.saturating_sub(bytes);
        if release == 0 {
            return;
        }
        self.bytes -= release;
        let released_request = self.requested - self.requested.min(bytes);
        self.requested -= released_request;
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.used = state.used.saturating_sub(release);
        state.requested_used = state.requested_used.saturating_sub(released_request);
        let has_waiters = !state.queue.is_empty();
        drop(state);
        if let Some(envelope) = self.gate.envelope {
            envelope.release(0, release);
        }
        if has_waiters {
            self.gate.wakeups().notify_all();
        }
    }

    /// Note that this admission reused persistent off-heap scratch without
    /// allocating and freeing large heap buffers, so dropping it need not
    /// trigger allocator pressure relief.
    #[cfg(test)]
    pub(crate) fn cancel_relief(&mut self) {
        self.counts_for_relief = false;
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        #[cfg(test)]
        {
            let mut holders = self
                .gate
                .holders
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(at) = holders.iter().position(|owner| *owner == self.owner) {
                holders.swap_remove(at);
            }
        }
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.used = state.used.saturating_sub(self.bytes);
        state.requested_used = state.requested_used.saturating_sub(self.requested);
        if self.counts_for_relief {
            state.since_relief = state.since_relief.saturating_add(self.admitted);
        }
        // The system keeps the large regions a worker freed (they stay in the
        // process's footprint until idle exit), so once enough was released it
        // takes them back: when the gate drains, or at a bounded share of the
        // budget while workers keep it busy.
        let busy_threshold = (self.gate.limit() / 8).max(RELIEF_THRESHOLD_BYTES);
        let relieve = self.counts_for_relief
            && ((state.used == 0 && state.since_relief >= RELIEF_THRESHOLD_BYTES)
                || state.since_relief >= busy_threshold);
        if relieve {
            state.since_relief = 0;
        }
        let has_waiters = !state.queue.is_empty();
        drop(state);
        if let Some(envelope) = self.gate.envelope {
            envelope.release(0, self.bytes);
        }
        if has_waiters {
            self.gate.wakeups().notify_all();
        }
        if relieve {
            #[cfg(test)]
            self.gate
                .reliefs
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            release_freed_memory();
        }
    }
}

#[cfg(test)]
thread_local! {
    static WAITING_WHILE_HOLDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks the calling thread's wait in [`ByteAdmission::acquire`] until the
/// wait ends, however it ends.
#[cfg(test)]
struct WaitMark;

#[cfg(test)]
impl WaitMark {
    fn set(holding: bool) -> Self {
        WAITING_WHILE_HOLDING.with(|mark| mark.set(holding));
        Self
    }
}

#[cfg(test)]
impl Drop for WaitMark {
    fn drop(&mut self) {
        WAITING_WHILE_HOLDING.with(|mark| mark.set(false));
    }
}

/// Bytes released since the last relief that justify returning free pages to the OS.
pub(crate) const RELIEF_THRESHOLD_BYTES: usize = 16 * 1024 * 1024;

#[cfg(test)]
static RELIEF_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn relief_calls() -> usize {
    RELIEF_CALLS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The binary's own allocator release ([`on_release`]).
static RELEASE_HOOK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Have [`release_freed_memory`] also call `release`: the binary's global
/// allocator returning the pages it holds free (mimalloc's `mi_collect`),
/// which neither this crate nor the system allocator can reach. Set once,
/// before the first tool runs; a later call is ignored.
pub fn on_release(release: fn()) {
    let _ = RELEASE_HOOK.set(release);
}

/// Gives the system the large regions this process freed but its allocators
/// still hold: the binary's global allocator ([`on_release`]) and, on macOS,
/// the system zones (C libraries and the OS frameworks allocate there).
pub fn release_freed_memory() {
    #[cfg(test)]
    RELIEF_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(release) = RELEASE_HOOK.get() {
        release();
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: a null zone asks every zone to release what it can; the call
        // takes no pointer and frees only memory the allocator already holds free.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}

/// Bytes kept outside any memo that the memos give way to (the secret
/// scan's search caches): one reservation against [`MEMORY`], grown and
/// shrunk as its holders keep and drop.
static KEPT: std::sync::Mutex<Option<octocode_io::memo::Reservation<'static>>> =
    std::sync::Mutex::new(None);

/// Count `bytes` more kept against [`MEMORY`]: memo entries give way to them
/// as a reservation's do. `false` when they cannot fit even with every memo
/// emptied, and the holder keeps nothing more.
pub fn keep_bytes(bytes: usize) -> bool {
    keep_in(&MEMORY, &KEPT, bytes)
}

/// Count `bytes` kept no longer ([`keep_bytes`]).
pub fn unkeep_bytes(bytes: usize) {
    unkeep_in(&KEPT, bytes);
}

fn keep_in(
    budget: &'static MemoryBudget,
    kept: &std::sync::Mutex<Option<octocode_io::memo::Reservation<'static>>>,
    bytes: usize,
) -> bool {
    let mut kept = kept
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match kept.as_mut() {
        Some(reservation) => reservation.grow(bytes),
        None => budget
            .reserve(bytes)
            .map(|reservation| *kept = Some(reservation))
            .is_some(),
    }
}

fn unkeep_in(
    kept: &std::sync::Mutex<Option<octocode_io::memo::Reservation<'static>>>,
    bytes: usize,
) {
    if let Some(reservation) = kept
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        reservation.shrink(bytes);
    }
}

/// The tool calls this process runs. When the last running one ends, the
/// memory the calls grew the process by and freed goes back to the system
/// ([`release_freed_memory`]): the allocator would otherwise keep it, freed,
/// in the footprint until the process exits. Calls that grew it by no more
/// than [`RELIEF_THRESHOLD_BYTES`] release nothing, so a small call pays no
/// release.
pub static CALLS: Calls = Calls::new(own_footprint);

/// The binary's reader of this process's footprint ([`on_footprint`]).
static FOOTPRINT: std::sync::OnceLock<fn() -> Option<u64>> = std::sync::OnceLock::new();

/// Have [`CALLS`] read this process's footprint with `read`
/// ([`crate::process::own_memory_bytes`]): the process layer sits above this
/// one, so the binary passes it in. Set once, before the first tool runs; a
/// later call is ignored. Unset, no footprint is read and no call releases.
pub fn on_footprint(read: fn() -> Option<u64>) {
    let _ = FOOTPRINT.set(read);
}

/// This process's footprint ([`on_footprint`]); `None` where it cannot be
/// read.
fn own_footprint() -> Option<u64> {
    FOOTPRINT.get().and_then(|read| read())
}

/// The calls a process runs at once, and its footprint, read by `footprint`,
/// when the first of them started ([`CALLS`]).
pub struct Calls {
    /// `(calls running, footprint when the first of them started)`.
    state: std::sync::Mutex<(usize, Option<u64>)>,
    footprint: fn() -> Option<u64>,
}

impl Calls {
    #[must_use]
    pub const fn new(footprint: fn() -> Option<u64>) -> Self {
        Self {
            state: std::sync::Mutex::new((0, None)),
            footprint,
        }
    }

    /// A call starts. The first of calls that run together reads the
    /// footprint they grow the process from.
    pub fn start(&self) -> Call<'_> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.0 == 0 {
            state.1 = (self.footprint)();
        }
        state.0 += 1;
        Call {
            calls: self,
            open: true,
        }
    }

    /// A call ended: whether it was the last running and the calls grew the
    /// process by more than [`RELIEF_THRESHOLD_BYTES`].
    fn end(&self) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.0 = state.0.saturating_sub(1);
        if state.0 != 0 {
            return false;
        }
        let Some(from) = state.1.take() else {
            return false;
        };
        drop(state);
        (self.footprint)().is_some_and(|now| {
            now.saturating_sub(from) > crate::num::saturating_u64(RELIEF_THRESHOLD_BYTES)
        })
    }
}

/// One running call ([`Calls::start`]). Dropped without [`Call::ended`] (a
/// cancelled call), it ends and releases nothing.
#[must_use]
pub struct Call<'a> {
    calls: &'a Calls,
    open: bool,
}

impl Call<'_> {
    /// The call ended: `true` when it was the last one running and the calls
    /// grew the process by more than [`RELIEF_THRESHOLD_BYTES`], so the caller
    /// runs [`release_freed_memory`], off any async reactor (on a heap of
    /// hundreds of MB it takes milliseconds).
    #[must_use]
    pub fn ended(mut self) -> bool {
        self.open = false;
        self.calls.end()
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if self.open {
            let _ = self.calls.end();
        }
    }
}

/// Bytes held for one whole-file read, taken from the system apart from the
/// allocator: dropping them returns the pages at once, where the allocator
/// keeps a freed large block (dirty, in the process's footprint) until idle exit.
pub struct Region {
    #[cfg(unix)]
    ptr: *mut u8,
    #[cfg(not(unix))]
    heap: Vec<u8>,
    #[cfg(unix)]
    len: usize,
}

// SAFETY: the region is plain bytes owned by this value alone, with no
// interior mutability: moving it between threads is sound.
#[cfg(unix)]
unsafe impl Send for Region {}
// SAFETY: shared access only reads the bytes (`as_slice`); writes need `&mut self`.
#[cfg(unix)]
unsafe impl Sync for Region {}

/// Persistent per-thread scratch size (`512 KiB`) so routine source files are
/// read off the Rust heap without per-file `mmap` + `munmap` VM lock traffic.
pub(crate) const THREAD_SCRATCH_BYTES: usize = 512 * 1024;

#[cfg(test)]
static NEXT_SCRATCH_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(crate) fn thread_scratch_allocations() -> usize {
    usize::try_from(NEXT_SCRATCH_ID.load(std::sync::atomic::Ordering::Relaxed))
        .unwrap_or(usize::MAX)
}

#[cfg(test)]
pub(crate) fn current_thread_scratch_id() -> Option<u64> {
    THREAD_SCRATCH.with(|slot| {
        let id = slot.scratch_id.get();
        (id != 0).then_some(id)
    })
}

#[cfg(test)]
pub(crate) fn current_thread_scratch_in_use() -> bool {
    THREAD_SCRATCH.with(|slot| slot.in_use.get())
}

struct ScratchSlot {
    in_use: std::cell::Cell<bool>,
    region: std::cell::Cell<Option<Region>>,
    #[cfg(test)]
    scratch_id: std::cell::Cell<u64>,
}

impl ScratchSlot {
    const fn new() -> Self {
        Self {
            in_use: std::cell::Cell::new(false),
            region: std::cell::Cell::new(None),
            #[cfg(test)]
            scratch_id: std::cell::Cell::new(0),
        }
    }
}

/// Restores a thread's [`THREAD_SCRATCH`] mapping and clears its borrow flag
/// on normal return or panic unwind so persistent worker threads stay reusable.
struct ScratchGuard<'a> {
    slot: &'a ScratchSlot,
    region: Option<Region>,
}

impl Drop for ScratchGuard<'_> {
    fn drop(&mut self) {
        self.slot.region.set(self.region.take());
        self.slot.in_use.set(false);
    }
}

thread_local! {
    static THREAD_SCRATCH: ScratchSlot = const { ScratchSlot::new() };
}

impl Region {
    /// A zeroed region of `len` bytes.
    pub fn new(len: usize) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            if len == 0 {
                return Ok(Self {
                    ptr: std::ptr::NonNull::<u8>::dangling().as_ptr(),
                    len,
                });
            }
            // SAFETY: an anonymous private mapping takes no file or address.
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANON,
                    -1,
                    0,
                )
            };
            if ptr == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self {
                ptr: ptr.cast(),
                len,
            })
        }
        #[cfg(not(unix))]
        {
            Ok(Self { heap: vec![0; len] })
        }
    }

    /// Reads up to `len` bytes from `reader` into a reusable per-thread
    /// [`Region`] when `len < THREAD_SCRATCH_BYTES` (probing one extra byte to
    /// report whether `reader` reached EOF at `filled <= len`), falling back to
    /// a dedicated [`Self::read_from`] mapping for larger files or recursive
    /// re-entry. Zero bytes are allocated on the Rust `GlobalAlloc` heap.
    pub fn with_thread_read<R>(
        mut reader: impl std::io::Read,
        len: usize,
        stopped: &dyn Fn() -> std::io::Result<()>,
        f: impl FnOnce(&[u8], bool) -> std::io::Result<R>,
    ) -> std::io::Result<R> {
        const CHUNK: usize = 8 * 1024 * 1024;
        let mut f_opt = Some(f);
        if len < THREAD_SCRATCH_BYTES {
            let borrowed = THREAD_SCRATCH.with(|slot| {
                if slot.in_use.replace(true) {
                    return None;
                }
                let mut guard = ScratchGuard {
                    slot,
                    region: slot.region.take(),
                };
                if guard.region.is_none()
                    && let Ok(allocated) = Self::new(THREAD_SCRATCH_BYTES)
                {
                    #[cfg(test)]
                    {
                        let id =
                            NEXT_SCRATCH_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        slot.scratch_id.set(id);
                    }
                    guard.region = Some(allocated);
                }
                let region = guard.region.as_mut()?;
                let cap = len + 1;
                let room = &mut region.as_mut_slice()[..cap];
                let mut filled = 0;
                let eof = loop {
                    if filled >= cap {
                        break false;
                    }
                    if let Err(err) = stopped() {
                        return Some(Err(err));
                    }
                    let end = cap.min(filled + CHUNK);
                    match reader.read(&mut room[filled..end]) {
                        Ok(0) => break true,
                        Ok(read) => filled += read,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => return Some(Err(error)),
                    }
                };
                let cb = f_opt.take()?;
                Some(cb(&room[..filled], eof))
            });
            if let Some(result) = borrowed {
                return result;
            }
        }
        let Some(cb) = f_opt else {
            return Err(std::io::Error::other("scratch callback already invoked"));
        };
        let probe_len = len.saturating_add(1);
        let (region, filled) = Self::read_from(reader, probe_len, stopped)?;
        let eof = filled <= len;
        cb(&region.as_slice()[..filled], eof)
    }

    /// The first `len` bytes `reader` gives, in one region sized from them
    /// (no growth chain), read in chunks; how many it holds is the returned
    /// count, fewer when the reader ends first. `stopped` is asked before
    /// each chunk and its error ends the read, so a cancelled caller does
    /// not wait for a large read to finish.
    pub fn read_from(
        mut reader: impl std::io::Read,
        len: usize,
        stopped: &dyn Fn() -> std::io::Result<()>,
    ) -> std::io::Result<(Self, usize)> {
        const CHUNK: usize = 8 * 1024 * 1024;
        let mut region = Self::new(len)?;
        let mut filled = 0;
        let room = region.as_mut_slice();
        while filled < room.len() {
            stopped()?;
            let end = room.len().min(filled + CHUNK);
            match reader.read(&mut room[filled..end]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok((region, filled))
    }

    pub fn as_slice(&self) -> &[u8] {
        #[cfg(unix)]
        {
            // SAFETY: `ptr` maps `len` initialized (zeroed) bytes this value owns.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
        #[cfg(not(unix))]
        {
            &self.heap
        }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        #[cfg(unix)]
        {
            // SAFETY: as `as_slice`, and `&mut self` is the only access.
            unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
        }
        #[cfg(not(unix))]
        {
            &mut self.heap
        }
    }
}

#[cfg(unix)]
impl Drop for Region {
    fn drop(&mut self) {
        if self.len > 0 {
            // SAFETY: unmaps exactly the mapping `new` made.
            unsafe {
                libc::munmap(self.ptr.cast(), self.len);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_limit;

#[cfg(test)]
mod tests;
