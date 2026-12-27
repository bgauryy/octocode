//! The generic pool and its acquire path: reuse a live entry, share one
//! in-flight start per key, back off a failing start, and lease under the
//! state lock.

use super::LspPoolOptions;
use super::pool_client::PoolClient;
use super::start_guards::StartCancellationGuard;
use super::state::{
    InFlight, Retirement, SharedError, SharedResult, State, WaiterGuard, busy_overflow_pending,
    evict_overflow, inflight_is_current, remove_lru, resident_over_budget, shared_error,
    touch_entry,
};
use crate::clock::LspClock;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant};

/// Acquire attempts [`GenericPool::acquire_leased_with_budget`] makes when the entry it
/// was handed is replaced before it can be leased.
const LEASE_ATTEMPTS: usize = 3;

/// Result of a deadline-bounded [`GenericPool::acquire_leased_until`].
pub(super) enum TimedAcquire<C, L> {
    Leased(C, L),
    Cleared,
    Starting,
}

pub(super) struct GenericPool<C: PoolClient> {
    pub(super) options: LspPoolOptions,
    pub(super) state: Arc<Mutex<State<C>>>,
    pub(super) count: Arc<AtomicUsize>,
    /// The pools that share this pool's memory budget, itself included
    /// ([`GenericPool::share_memory_budget`]).
    pub(super) sharers: Arc<AtomicUsize>,
    /// The time idle expiry and start backoff run on; the pool's clients
    /// get it too.
    pub(super) clock: LspClock,
}

impl<C: PoolClient> Clone for GenericPool<C> {
    fn clone(&self) -> Self {
        Self {
            options: self.options,
            state: Arc::clone(&self.state),
            count: Arc::clone(&self.count),
            sharers: Arc::clone(&self.sharers),
            clock: self.clock.clone(),
        }
    }
}

/// `options` with the memory budget cut to one pool's part among `sharers`.
pub(super) fn budgeted_options(options: &LspPoolOptions, sharers: &AtomicUsize) -> LspPoolOptions {
    let sharers = sharers.load(Ordering::Relaxed).max(1) as u64;
    let budget = options.max_resident_bytes;
    LspPoolOptions {
        max_resident_bytes: if budget == 0 {
            0
        } else {
            (budget / sharers).max(1)
        },
        ..*options
    }
}

impl<C: PoolClient> GenericPool<C> {
    pub(super) fn new(options: LspPoolOptions) -> Self {
        Self::with_clock(options, LspClock::default())
    }

    pub(super) fn with_clock(mut options: LspPoolOptions, clock: LspClock) -> Self {
        options.idle_timeout_ms = options.idle_timeout_ms.max(1);
        options.max_entries = options.max_entries.max(1);
        Self {
            options,
            state: Arc::new(Mutex::new(State::new(
                std::num::NonZeroUsize::new(options.max_entries)
                    .unwrap_or(std::num::NonZeroUsize::MIN),
            ))),
            count: Arc::new(AtomicUsize::new(0)),
            sharers: Arc::new(AtomicUsize::new(1)),
            clock,
        }
    }

    /// State that `sharers` pools (this one included) share the memory
    /// budget: each keeps an equal part, so together they hold no more than
    /// the budget one pool alone would. A count below one is one.
    pub(super) fn share_memory_budget(&self, sharers: usize) {
        self.sharers.store(sharers.max(1), Ordering::Relaxed);
    }

    /// The options eviction runs on: the pool's own, with the memory budget
    /// cut to this pool's part. A budget stays a budget (never a part of
    /// zero, which means none), and no budget stays none.
    pub(super) fn budgeted(&self) -> LspPoolOptions {
        budgeted_options(&self.options, &self.sharers)
    }

    pub(super) fn idle_timeout(&self) -> Duration {
        Duration::from_millis(self.options.idle_timeout_ms)
    }

    #[cfg(test)]
    pub(super) async fn acquire<F, Fut>(
        &self,
        key: String,
        family: String,
        factory: F,
    ) -> SharedResult<C>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = SharedResult<C>> + Send + 'static,
    {
        let (inflight, _waiter) = self.register_or_join(key, family, factory).await?;
        inflight.wait().await
    }

    /// Join an existing [`InFlight`] supervisor for `key` or spawn a new
    /// ref-counted supervisor task. Cancelling any single caller only drops
    /// its [`WaiterGuard`]; the supervisor aborts startup only when all
    /// waiters are gone (and `keep_warming` was not requested).
    async fn register_or_join<F, Fut>(
        &self,
        key: String,
        family: String,
        factory: F,
    ) -> std::result::Result<(Arc<InFlight<C>>, WaiterGuard<C>), SharedError>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = SharedResult<C>> + Send + 'static,
    {
        enum Action<C: PoolClient> {
            Wait {
                inflight: Arc<InFlight<C>>,
                waiter: WaiterGuard<C>,
            },
            Validate {
                inflight: Arc<InFlight<C>>,
                waiter: WaiterGuard<C>,
                client: C,
                entry_id: u64,
            },
            Start {
                inflight: Arc<InFlight<C>>,
                waiter: WaiterGuard<C>,
            },
            BackingOff(SharedError),
        }

        let action = {
            let mut state = self.state.lock().await;
            let now = self.clock.now();
            let current = state.inflight.get(&key).cloned();
            let backing_off = if state.entries.contains_key(&key) {
                None
            } else {
                state
                    .backoff
                    .get(&key)
                    .filter(|backoff| now < backoff.retry_at)
                    .map(|backoff| Arc::clone(&backoff.last_error))
            };
            if let Some(inflight) = current.filter(|inflight| !inflight.is_cancelled()) {
                let waiter = inflight.add_waiter();
                Action::Wait { inflight, waiter }
            } else if let Some(error) = backing_off {
                // Lazy restart with backoff: a key whose start keeps failing
                // fails fast with its last error until the window elapses.
                Action::BackingOff(error)
            } else {
                state.inflight.remove(&key);
                let inflight = Arc::new(InFlight::new());
                let waiter = inflight.add_waiter();
                state.inflight.insert(key.clone(), Arc::clone(&inflight));
                match state.entries.get(&key) {
                    Some(entry) => Action::Validate {
                        inflight,
                        waiter,
                        client: entry.client.clone(),
                        entry_id: entry.id,
                    },
                    None => Action::Start { inflight, waiter },
                }
            }
        };

        match action {
            Action::Wait { inflight, waiter } => Ok((inflight, waiter)),
            Action::BackingOff(error) => Err(error),
            Action::Validate {
                inflight,
                waiter,
                client,
                entry_id,
            } => {
                // Construct the replacement future only if validation fails:
                // box a `FnOnce` factory? `factory` is not `'static`, so run
                // validation in a supervisor only if we can; wait — `F` may
                // borrow `&factory` from `acquire_leased`. Call `factory`
                // lazily? No, `factory()` produces a `'static` future `Fut`!
                // Wait: calling `factory()` eagerly when the existing client
                // is healthy would run synchronous setup inside `factory()`!
                // Therefore check `client.alive()` first on the supervisor
                // ONLY if we pass a `OnceLock`/lazy or check how `factory` is
                // used: in `pool.rs`, `factory()` creates a `NativeLspClient`
                // and inserts `StartingEntry`! So we MUST NOT call `factory()`
                // until we know we actually need to start a new client!
                // Instead, run validation under a waiter-aware select here if
                // validation succeeds, and if it needs a fresh start, spawn
                // the `factory()` future on the supervisor!
                let mut cancellation = StartCancellationGuard::new(
                    key.clone(),
                    Arc::clone(&self.state),
                    Arc::clone(&inflight),
                );
                let alive = tokio::select! {
                    biased;
                    () = inflight.wait_abandoned() => {
                        return Err(shared_error("LSP client startup was cancelled"));
                    }
                    alive = client.alive() => alive,
                };
                if alive {
                    let config_changed = tokio::select! {
                        biased;
                        () = inflight.wait_abandoned() => {
                            return Err(shared_error("LSP client startup was cancelled"));
                        }
                        changed = client.project_config_changed() => changed,
                    };
                    if config_changed {
                        match self
                            .retire_if_idle(&key, &inflight, &client, entry_id)
                            .await
                        {
                            Retirement::Retired => {
                                cancellation.track_client(client.clone());
                                client.stop().await;
                                cancellation.disarm();
                                let future = factory();
                                let supervisor = self.clone();
                                let supervisor_inflight = Arc::clone(&inflight);
                                tokio::spawn(async move {
                                    let _ = supervisor
                                        .finish_start(key, family, supervisor_inflight, future)
                                        .await;
                                });
                                return Ok((inflight, waiter));
                            }
                            Retirement::Superseded => {
                                cancellation.disarm();
                                return Ok((inflight, waiter));
                            }
                            // In use: keep serving it; the next acquire that
                            // finds it idle replaces it.
                            Retirement::Busy => {}
                        }
                    }
                    enum Revalidated<C> {
                        Reused(Vec<C>),
                        Superseded,
                        Removed,
                    }
                    let outcome = {
                        let mut state = self.state.lock().await;
                        if !inflight_is_current(&state, &key, &inflight) {
                            Revalidated::Superseded
                        } else if state.entries.get(&key).map(|entry| entry.id) != Some(entry_id) {
                            Revalidated::Removed
                        } else {
                            touch_entry(&mut state, &key, self.clock.now());
                            // Lease before eviction so the reused client cannot
                            // be evicted while we stop overflow clients.
                            inflight.hold_lease(client.lease_guard());
                            let evicted = evict_overflow(&mut state, &self.budgeted(), &key);
                            self.drain_busy_overflow(&mut state);
                            self.count.store(state.entries.len(), Ordering::SeqCst);
                            state.inflight.remove(&key);
                            Revalidated::Reused(evicted)
                        }
                    };
                    cancellation.disarm();
                    match outcome {
                        Revalidated::Reused(evicted) => {
                            for stale in evicted {
                                stale.stop().await;
                            }
                            inflight.complete(Ok(Some(client)));
                            return Ok((inflight, waiter));
                        }
                        Revalidated::Superseded => return Ok((inflight, waiter)),
                        Revalidated::Removed => {
                            let future = factory();
                            let supervisor = self.clone();
                            let supervisor_inflight = Arc::clone(&inflight);
                            tokio::spawn(async move {
                                let _ = supervisor
                                    .finish_start(key, family, supervisor_inflight, future)
                                    .await;
                            });
                            return Ok((inflight, waiter));
                        }
                    }
                }

                let should_start = {
                    let mut state = self.state.lock().await;
                    if !inflight_is_current(&state, &key, &inflight) {
                        false
                    } else {
                        if state.entries.get(&key).map(|entry| entry.id) == Some(entry_id) {
                            state.entries.remove(&key);
                            self.count.store(state.entries.len(), Ordering::SeqCst);
                            remove_lru(&mut state.lru, &key);
                        }
                        true
                    }
                };
                if !should_start {
                    cancellation.disarm();
                    return Ok((inflight, waiter));
                }
                cancellation.track_client(client.clone());
                client.stop().await;
                cancellation.disarm();
                let future = factory();
                let supervisor = self.clone();
                let supervisor_inflight = Arc::clone(&inflight);
                tokio::spawn(async move {
                    let _ = supervisor
                        .finish_start(key, family, supervisor_inflight, future)
                        .await;
                });
                Ok((inflight, waiter))
            }
            Action::Start { inflight, waiter } => {
                let future = factory();
                let supervisor = self.clone();
                let supervisor_inflight = Arc::clone(&inflight);
                tokio::spawn(async move {
                    let _ = supervisor
                        .finish_start(key, family, supervisor_inflight, future)
                        .await;
                });
                Ok((inflight, waiter))
            }
        }
    }

    /// Remove `client` (the entry `entry_id` of `key`) from the pool for
    /// replacement, unless it is in use. The busy check and the removal share
    /// the state lock that leasing takes, so no lease can start on a client
    /// that is being retired.
    async fn retire_if_idle(
        &self,
        key: &str,
        inflight: &Arc<InFlight<C>>,
        client: &C,
        entry_id: u64,
    ) -> Retirement {
        let mut state = self.state.lock().await;
        if !inflight_is_current(&state, key, inflight) {
            return Retirement::Superseded;
        }
        if state.entries.get(key).map(|entry| entry.id) != Some(entry_id) || client.busy() {
            return Retirement::Busy;
        }
        state.entries.remove(key);
        self.count.store(state.entries.len(), Ordering::SeqCst);
        remove_lru(&mut state.lru, key);
        Retirement::Retired
    }

    /// Single-lock warm fast-path: when `key` is already pooled, has no
    /// in-flight start/revalidation, passes the lock-free liveness check, and
    /// needs no idle project-config revalidation (either no config watch or
    /// already busy), touch LRU, take the caller's lease, evict/drain any
    /// overflow, and compute `over_budget` under ONE `state.lock()`.
    async fn try_warm_fast_path<L>(
        &self,
        key: &str,
        lease: &impl Fn(&C, Option<(u64, u64)>) -> L,
    ) -> Option<(C, L)> {
        let (client, held, evicted) = {
            let mut state = self.state.lock().await;
            if state.inflight.contains_key(key) {
                return None;
            }
            let client = state.entries.get(key)?.client.clone();
            if !client.is_alive_fast() {
                return None;
            }
            if client.has_project_config_watch() && !client.busy() {
                return None;
            }
            touch_entry(&mut state, key, self.clock.now());
            // Lease before eviction so this client is marked busy immediately
            // and cannot be evicted or idled out; attach `over_budget` after
            // overflow eviction/drain under the same lock.
            let options = self.budgeted();
            let _keep_busy = client.lease_guard();
            let evicted = evict_overflow(&mut state, &options, key);
            self.drain_busy_overflow(&mut state);
            self.count.store(state.entries.len(), Ordering::SeqCst);
            let over_budget = resident_over_budget(&state.entries, &options)
                .filter(|_| busy_overflow_pending(&state, &options));
            let held = lease(&client, over_budget);
            drop(_keep_busy);
            (client, held, evicted)
        };
        if !evicted.is_empty() {
            tokio::spawn(async move {
                for stale in evicted {
                    stale.stop().await;
                }
            });
        }
        Some((client, held))
    }

    /// Acquire an entry, then lease the client under the state lock
    /// while it is still the pooled entry. The idle timer and LRU eviction
    /// check `busy()` under the same lock, so no reaper can stop the client
    /// between acquire and lease. An entry replaced in that window is
    /// re-acquired (bounded); the last attempt leases what it got.
    #[cfg(test)]
    pub(super) async fn acquire_leased<F, Fut, L>(
        &self,
        key: String,
        family: String,
        factory: F,
        lease: impl Fn(&C) -> L,
    ) -> SharedResult<(C, L)>
    where
        F: Fn() -> Fut + Send + Sync,
        Fut: Future<Output = SharedResult<C>> + Send + 'static,
    {
        self.acquire_leased_with_budget(key, family, factory, |client, _| lease(client))
            .await
    }

    /// Acquire and lease an entry, passing the inline `over_budget` status
    /// captured under the same pool lock into `lease`.
    pub(super) async fn acquire_leased_with_budget<F, Fut, L>(
        &self,
        key: String,
        family: String,
        factory: F,
        lease: impl Fn(&C, Option<(u64, u64)>) -> L,
    ) -> SharedResult<(C, L)>
    where
        F: Fn() -> Fut + Send + Sync,
        Fut: Future<Output = SharedResult<C>> + Send + 'static,
    {
        if let Some(leased) = self.try_warm_fast_path(&key, &lease).await {
            return Ok(Some(leased));
        }
        for attempt in 1..=LEASE_ATTEMPTS {
            let (inflight, _waiter) = self
                .register_or_join(key.clone(), family.clone(), &factory)
                .await?;
            let Some(client) = inflight.wait().await? else {
                return Ok(None);
            };
            // `inflight` still holds `install_lease` here so `client` cannot
            // be evicted before we take the caller's own lease under `state`.
            let state = self.state.lock().await;
            let pooled = state
                .entries
                .get(&key)
                .is_some_and(|entry| entry.client.same(&client));
            if pooled {
                let options = self.budgeted();
                let over_budget = resident_over_budget(&state.entries, &options)
                    .filter(|_| busy_overflow_pending(&state, &options));
                let held = lease(&client, over_budget);
                drop(state);
                return Ok(Some((client, held)));
            }
            drop(state);
            if attempt == LEASE_ATTEMPTS {
                // Never hand out an entry the pool no longer holds: its idle
                // timer is gone and a request on it would fail unexplained.
                return Err(shared_error(
                    "the pooled language server was replaced repeatedly while being leased; retry",
                ));
            }
        }
        Ok(None)
    }

    /// [`Self::acquire_leased_with_budget`] bounded by `deadline`: if `deadline`
    /// elapses while the server is still starting, marks the in-flight supervisor
    /// `keep_warming` so the start finishes in the background and returns
    /// [`TimedAcquire::Starting`]. Dropping the caller's future before
    /// `deadline` (explicit cancel) does NOT set `keep_warming`, so a start
    /// with 0 remaining waiters aborts cleanly.
    pub(super) async fn acquire_leased_until<F, Fut, L>(
        &self,
        key: String,
        family: String,
        factory: F,
        lease: impl Fn(&C, Option<(u64, u64)>) -> L,
        deadline: Instant,
    ) -> std::result::Result<TimedAcquire<C, L>, SharedError>
    where
        F: Fn() -> Fut + Send + Sync,
        Fut: Future<Output = SharedResult<C>> + Send + 'static,
    {
        if let Some((client, held)) = self.try_warm_fast_path(&key, &lease).await {
            return Ok(TimedAcquire::Leased(client, held));
        }
        for attempt in 1..=LEASE_ATTEMPTS {
            let (inflight, waiter) = match self
                .clock
                .timeout_at(
                    deadline,
                    self.register_or_join(key.clone(), family.clone(), &factory),
                )
                .await
            {
                Ok(registered) => registered?,
                Err(_) => return Ok(TimedAcquire::Starting),
            };
            let client = match self.clock.timeout_at(deadline, inflight.wait()).await {
                Ok(Ok(Some(client))) => client,
                Ok(Ok(None)) => return Ok(TimedAcquire::Cleared),
                Ok(Err(error)) => return Err(error),
                Err(_) => {
                    // Caller's deadline elapsed (not explicit cancellation):
                    // keep the background start warming so the next retry joins it.
                    inflight.keep_warming();
                    drop(waiter);
                    return Ok(TimedAcquire::Starting);
                }
            };
            let state = self.state.lock().await;
            let pooled = state
                .entries
                .get(&key)
                .is_some_and(|entry| entry.client.same(&client));
            if pooled {
                let options = self.budgeted();
                let over_budget = resident_over_budget(&state.entries, &options)
                    .filter(|_| busy_overflow_pending(&state, &options));
                let held = lease(&client, over_budget);
                drop(state);
                return Ok(TimedAcquire::Leased(client, held));
            }
            drop(state);
            if attempt == LEASE_ATTEMPTS {
                return Err(shared_error(
                    "the pooled language server was replaced repeatedly while being leased; retry",
                ));
            }
        }
        Ok(TimedAcquire::Cleared)
    }
}
