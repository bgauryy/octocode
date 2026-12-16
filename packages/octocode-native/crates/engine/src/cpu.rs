//! The process-wide CPU budget every parallel fan-out sizes itself from.
//!
//! A call that computes on this host's cores holds a [`Computing`] guard
//! while it runs. A fan-out sized while `k` calls compute takes the fair
//! share `cores / k`, at least one thread, so concurrent calls split the
//! cores instead of each sizing its pools as if it had the machine to
//! itself. Every call keeps at least one thread, so a small call never
//! waits behind a large one, and no work is cut: a smaller share runs the
//! same work on fewer threads. A share is taken when a fan-out starts; a
//! call that starts later shrinks the fan-outs started after it.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

/// The cores one process shares among the calls computing on them.
#[derive(Debug)]
pub struct CpuBudget {
    cores: usize,
    computing: AtomicUsize,
}

/// One call computing on a [`CpuBudget`]'s cores; dropping it returns the
/// call's share to the others.
#[must_use = "the call stops counting toward the budget when the guard drops"]
#[derive(Debug)]
pub struct Computing<'a>(&'a CpuBudget);

impl Drop for Computing<'_> {
    fn drop(&mut self) {
        self.0.computing.fetch_sub(1, Ordering::AcqRel);
    }
}

impl CpuBudget {
    /// A budget of `cores` (at least one).
    #[must_use]
    pub const fn new(cores: usize) -> Self {
        Self {
            cores: if cores == 0 { 1 } else { cores },
            computing: AtomicUsize::new(0),
        }
    }

    /// Count one more call computing until the guard drops.
    pub fn enter(&self) -> Computing<'_> {
        self.computing.fetch_add(1, Ordering::AcqRel);
        Computing(self)
    }

    /// The threads one computing call's fan-out takes now: the cores
    /// divided among the calls computing (all of them when none is), at
    /// least one.
    #[must_use]
    pub fn share(&self) -> usize {
        (self.cores / self.computing.load(Ordering::Acquire).max(1)).max(1)
    }

    /// Every core of the budget.
    #[must_use]
    pub const fn cores(&self) -> usize {
        self.cores
    }
}

/// The host's cores; one when the count is unknown, so an unproven host
/// never runs more threads than it can. Read once: the process's budget
/// ([`host`]) is sized from the first reading, and on Linux a reading walks
/// the cgroup files (`/proc/self/cgroup`, `cpu.max`) for every parallel run.
#[must_use]
pub fn host_cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| {
        #[cfg(test)]
        HOST_CORE_READS.fetch_add(1, Ordering::Relaxed);
        std::thread::available_parallelism().map_or(1, usize::from)
    })
}

/// How many times [`host_cores`] asked the system.
#[cfg(test)]
pub(crate) static HOST_CORE_READS: AtomicUsize = AtomicUsize::new(0);

/// This process's budget over the host's cores.
pub fn host() -> &'static CpuBudget {
    static HOST: LazyLock<CpuBudget> = LazyLock::new(|| CpuBudget::new(host_cores()));
    &HOST
}

/// Unwound panic payload caught from a [`run_parallel`] worker closure.
pub struct WorkerPanic {
    payload: Box<dyn Any + Send + 'static>,
}

impl std::fmt::Debug for WorkerPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerPanic").finish_non_exhaustive()
    }
}

impl std::fmt::Display for WorkerPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("worker panicked")
    }
}

impl std::error::Error for WorkerPanic {}

impl WorkerPanic {
    /// Resume unwinding the caught worker panic on the calling thread.
    pub fn resume_unwind(self) -> ! {
        std::panic::resume_unwind(self.payload)
    }
}

static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();

fn build_pool(threads: usize) -> Option<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|index| format!("octocode-cpu-{index}"))
        .build()
        .ok()
}

fn cpu_pool() -> Option<&'static rayon::ThreadPool> {
    static INIT: Mutex<()> = Mutex::new(());
    if let Some(pool) = POOL.get() {
        return Some(pool);
    }
    let _guard = INIT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pool) = POOL.get() {
        return Some(pool);
    }
    let desired = host_cores();
    if desired <= 1 {
        return None;
    }
    let built = build_pool(desired).or_else(|| (desired > 2).then(|| build_pool(2)).flatten())?;
    let _ = POOL.set(built);
    POOL.get()
}

/// Whether the calling thread is one of the persistent [`CpuPool`] workers.
#[cfg(test)]
pub(crate) fn on_pool_thread() -> bool {
    POOL.get()
        .is_some_and(|pool| pool.current_thread_index().is_some())
}

/// Execute `workers` (`1..=host_cores()`) cooperative worker closures on the
/// process-wide persistent CPU pool, keeping worker thread-local scratch
/// (`THREAD_SCRATCH`), Tree-sitter parsers and regex DFAs warm across calls.
///
/// When `workers == 0` nothing runs; when `workers == 1`, `host_cores() == 1`,
/// or pool construction fails, worker `0` executes inline on the calling
/// thread without spawning. Every worker inherits the caller's
/// [`octocode_io::notice::carried`] scope, [`crate::deep_stack::current_stop`]
/// cancellation flag, and [`crate::contain::current`] panic-reporting scope,
/// and isolates panics via [`std::panic::catch_unwind`].
pub fn run_parallel<R, F>(workers: usize, f: F) -> Result<Vec<R>, WorkerPanic>
where
    R: Send,
    F: Fn(usize) -> R + Sync,
{
    if workers == 0 {
        return Ok(Vec::new());
    }
    let workers = workers.min(host_cores());
    if workers <= 1 {
        return catch_unwind(AssertUnwindSafe(|| vec![f(0)]))
            .map_err(|payload| WorkerPanic { payload });
    }
    let Some(pool) = cpu_pool() else {
        return catch_unwind(AssertUnwindSafe(|| vec![f(0)]))
            .map_err(|payload| WorkerPanic { payload });
    };
    let workers = workers.min(pool.current_num_threads()).max(1);
    if workers <= 1 {
        return catch_unwind(AssertUnwindSafe(|| vec![f(0)]))
            .map_err(|payload| WorkerPanic { payload });
    }
    let f = &f;
    let stop = crate::deep_stack::current_stop();
    let contain_scope = crate::contain::current();
    #[cfg(any(test, feature = "test-hooks"))]
    let settled = crate::stamp::settled_through();
    let slots = (0..workers)
        .map(|_| Mutex::new(None))
        .collect::<Vec<Mutex<Option<std::thread::Result<R>>>>>();
    let slots_ref = &slots;
    let stop_ref = &stop;
    let mut tasks = (0..workers)
        .map(|worker_idx| {
            let contain_scope = contain_scope.clone();
            octocode_io::notice::carried(move || {
                let run_worker = || {
                    crate::contain::adopt(contain_scope, || match stop_ref {
                        Some(flag) => crate::deep_stack::while_stoppable(flag, || f(worker_idx)),
                        None => f(worker_idx),
                    })
                };
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    #[cfg(any(test, feature = "test-hooks"))]
                    {
                        crate::stamp::with_settled_through(settled, run_worker)
                    }
                    #[cfg(not(any(test, feature = "test-hooks")))]
                    {
                        run_worker()
                    }
                }));
                *slots_ref[worker_idx]
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(outcome);
            })
        })
        .collect::<Vec<_>>();
    pool.scope(|scope| {
        let inline = tasks.pop();
        for task in tasks {
            scope.spawn(move |_| task());
        }
        if let Some(task) = inline {
            task();
        }
    });
    let mut results = Vec::with_capacity(workers);
    for slot in slots {
        match slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Some(Ok(value)) => results.push(value),
            Some(Err(payload)) => return Err(WorkerPanic { payload }),
            None => {
                return Err(WorkerPanic {
                    payload: Box::new("cpu pool worker did not record an outcome"),
                });
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests;
