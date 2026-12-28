//! Bounded large-stack worker pool for recursive parsers and AST walks.
//!
//! oxc parse/visit (and the tree-sitter signature recursion) have no depth
//! guard, so they run on threads with a 64 MB native stack instead of the
//! caller's thread. A file nested deeper than that stack holds never reaches
//! oxc (`signatures::js_oxc::nesting`): an overflow aborts the process. Jobs go to one lazily built rayon pool (`POOL_THREADS`
//! workers) rather than a fresh thread per call, so concurrent or cancelled
//! calls can never grow the thread count past the pool size.
//!
//! A job runs to completion unless its caller's work is cancelled: a caller
//! running under [`while_stoppable`] whose flag is raised stops waiting and
//! raises the job's cancel flag. No clock ends a job, so what a job returns
//! never depends on machine load. Walks poll `job_cancelled` and stop
//! descending, and a job still queued when its caller stopped is skipped.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const STACK_SIZE: usize = 64 * 1024 * 1024;
const MIN_POOL_THREADS: usize = 2;
const MAX_POOL_THREADS: usize = 16;
/// How often a waiting caller looks at its stop flag: the latency of a
/// cancellation, not a limit on the job.
const STOP_POLL: Duration = Duration::from_millis(20);

fn pool_threads() -> usize {
    crate::cpu::host_cores().clamp(MIN_POOL_THREADS, MAX_POOL_THREADS)
}

fn build_pool(threads: usize) -> Option<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .stack_size(STACK_SIZE)
        .thread_name(|index| format!("octocode-deep-stack-{index}"))
        .build()
        .ok()
}

/// The pool, once built ([`pool`]).
static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();

fn pool() -> Option<&'static rayon::ThreadPool> {
    static INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if let Some(pool) = POOL.get() {
        return Some(pool);
    }
    let _guard = INIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pool) = POOL.get() {
        return Some(pool);
    }
    let desired = pool_threads();
    let built = build_pool(desired)
        .or_else(|| {
            (desired > MIN_POOL_THREADS)
                .then(|| build_pool(MIN_POOL_THREADS))
                .flatten()
        })
        .or_else(|| build_pool(1))?;
    let _ = POOL.set(built);
    POOL.get()
}

thread_local! {
    static CURRENT_CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    /// The stop flag of the work this thread runs, set by [`while_stoppable`].
    static CALLER_STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// `true` once the caller of the running deep-stack job stopped waiting for
/// it. Walks poll this to stop early; always `false` off the pool.
#[must_use]
pub fn job_cancelled() -> bool {
    CURRENT_CANCEL.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    })
}

struct CallerStopScope(Option<Arc<AtomicBool>>);

impl Drop for CallerStopScope {
    fn drop(&mut self) {
        CALLER_STOP.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

/// Run `f` as stoppable work: a deep-stack job it waits on is cancelled once
/// `stopped` is raised (the caller's own cancellation), never by a clock.
/// A request runs its work under its stop flag, and work it hands to another
/// thread runs there under the same flag ([`current_stop`]).
pub fn while_stoppable<R>(stopped: &Arc<AtomicBool>, f: impl FnOnce() -> R) -> R {
    let _scope = CallerStopScope(CALLER_STOP.with(|slot| slot.replace(Some(Arc::clone(stopped)))));
    f()
}

/// The stop flag of the work this thread runs ([`while_stoppable`]), for
/// the threads it hands work to.
#[must_use]
pub fn current_stop() -> Option<Arc<AtomicBool>> {
    CALLER_STOP.with(|slot| slot.borrow().clone())
}

/// `true` once the work this thread runs ([`while_stoppable`]) was stopped:
/// what it would do next is not wanted, a fallback included.
#[must_use]
pub fn caller_stopped() -> bool {
    CALLER_STOP.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    })
}

/// `true` when either the calling request ([`caller_stopped`]) or the running
/// deep-stack job ([`job_cancelled`]) was stopped.
#[must_use]
pub fn stopped() -> bool {
    caller_stopped() || job_cancelled()
}

/// Run a job on a pool thread, installing `cancel` as its cancel flag and
/// containing any panic (a panic escaping a rayon `spawn` aborts the process).
fn run_job<T: Default>(cancel: &Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    if cancel.load(Ordering::Relaxed) {
        return T::default();
    }
    let previous = CURRENT_CANCEL.with(|slot| slot.replace(Some(Arc::clone(cancel))));
    let result = catch_unwind(AssertUnwindSafe(f)).unwrap_or_default();
    CURRENT_CANCEL.with(|slot| *slot.borrow_mut() = previous);
    result
}

fn on_pool_thread(pool: &rayon::ThreadPool) -> bool {
    pool.current_thread_index().is_some()
}

/// `true` on a deep-stack worker: this thread already has [`STACK_SIZE`] of
/// stack, and a job handed to [`run_on_deep_stack`] runs here, nested. A
/// caller that would copy its input only to make a job `'static` runs it
/// here instead ([`run_here_on_deep_stack`]), borrowing that input.
#[must_use]
pub fn on_deep_stack() -> bool {
    POOL.get().is_some_and(on_pool_thread)
}

/// Run `f` here, as [`run_on_deep_stack`] runs a job nested in another: not
/// at all when the work was stopped or the outer job cancelled
/// (`T::default()`), otherwise under the outer job's cancel flag with its
/// panic contained. `f` never leaves this thread, so it may borrow. `None`,
/// with `f` not run, off a deep-stack worker ([`on_deep_stack`]): the caller
/// hands its job to [`run_on_deep_stack`].
pub fn run_here_on_deep_stack<T: Default>(f: impl FnOnce() -> T) -> Option<T> {
    on_deep_stack().then(|| {
        if caller_stopped() || job_cancelled() {
            T::default()
        } else {
            nested(f)
        }
    })
}

/// A job nested in a pool job, run inline: blocking on our own pool could
/// deadlock once every worker waits. It runs under the outer job's cancel
/// flag, or the caller's stop when a parallel scan runs directly on the
/// pool.
fn nested<T: Default>(f: impl FnOnce() -> T) -> T {
    let inherited = CURRENT_CANCEL
        .with(|slot| slot.borrow().is_none())
        .then(current_stop)
        .flatten();
    match inherited {
        Some(stop) => run_job(&stop, f),
        None => catch_unwind(AssertUnwindSafe(f)).unwrap_or_default(),
    }
}

/// Run a parser or recursive AST walk on the large-stack pool and wait for it
/// until it finishes or the caller's work is stopped ([`while_stoppable`]).
/// Panics, pool-construction failure and a stopped caller yield `T::default()`.
pub fn run_on_deep_stack<T: Send + Default + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    if caller_stopped() || job_cancelled() {
        return T::default();
    }
    let Some(pool) = pool() else {
        return T::default();
    };
    // Nested call from a pool job: already on a large stack.
    if on_pool_thread(pool) {
        return nested(f);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::sync_channel::<T>(1);
    let job_cancel = Arc::clone(&cancel);
    // A panic the job contains is recorded where the caller contains its own.
    let scope = crate::contain::current();
    pool.spawn(move || {
        // If the caller already stopped, the send fails harmlessly.
        let _ = tx.send(crate::contain::adopt(scope, || run_job(&job_cancel, f)));
    });
    loop {
        match rx.recv_timeout(STOP_POLL) {
            Ok(value) => return value,
            Err(RecvTimeoutError::Timeout) if !caller_stopped() => {}
            Err(_) => {
                cancel.store(true, Ordering::Relaxed);
                return T::default();
            }
        }
    }
}

/// Run `f`, which borrows from its caller, on the large-stack pool and wait
/// for it: work whose recursion follows its input (structural pattern
/// compile and match) and must not take the caller's stack. The caller holds
/// the borrows, so it always waits for `f` rather than abandoning it like a
/// [`run_on_deep_stack`] job: `f` bounds its own work (a deadline). A panic
/// in `f` is recorded in the caller's containment scope and resumes on the
/// caller. A call from a pool thread runs inline, on the large stack it is
/// on. `None` when no pool could be built: nothing ran.
pub fn run_borrowing_on_deep_stack<T: Send>(f: impl FnOnce() -> T + Send) -> Option<T> {
    let pool = pool()?;
    Some(if on_pool_thread(pool) {
        f()
    } else {
        let scope = crate::contain::current();
        pool.install(move || crate::contain::adopt(scope, f))
    })
}

/// Run `workers` cooperative workers directly on the 64 MiB-stack pool,
/// carrying the caller's notice, stop and containment scopes to every worker.
/// When `workers == 0` nothing runs; when no pool could be built, worker `0`
/// runs inline on the caller's thread. A panic in any worker is contained on
/// the pool thread and resumed on the caller once all workers finish.
pub fn run_parallel_on_deep_stack(workers: usize, f: impl Fn(usize) + Sync) {
    if workers == 0 {
        return;
    }
    let Some(pool) = pool() else {
        f(0);
        return;
    };
    let workers = workers.min(pool.current_num_threads()).max(1);
    if workers == 1 {
        if on_pool_thread(pool) {
            f(0);
            return;
        }
        let stop = current_stop();
        let contain_scope = crate::contain::current();
        #[cfg(any(test, feature = "test-hooks"))]
        let settled = crate::stamp::settled_through();
        let task = octocode_io::notice::carried(|| {
            catch_unwind(AssertUnwindSafe(|| {
                let run_one = || {
                    crate::contain::adopt(contain_scope, || match &stop {
                        Some(flag) => while_stoppable(flag, || f(0)),
                        None => f(0),
                    });
                };
                #[cfg(any(test, feature = "test-hooks"))]
                crate::stamp::with_settled_through(settled, run_one);
                #[cfg(not(any(test, feature = "test-hooks")))]
                run_one();
            }))
        });
        if let Err(payload) = pool.install(task) {
            std::panic::resume_unwind(payload);
        }
        return;
    }
    let f = &f;
    let stop = current_stop();
    let contain_scope = crate::contain::current();
    #[cfg(any(test, feature = "test-hooks"))]
    let settled = crate::stamp::settled_through();
    let first_panic: std::sync::Mutex<Option<Box<dyn std::any::Any + Send + 'static>>> =
        std::sync::Mutex::new(None);
    let panic_slot = &first_panic;
    let stop_ref = &stop;
    let mut tasks = (0..workers)
        .map(|worker_idx| {
            let contain_scope = contain_scope.clone();
            octocode_io::notice::carried(move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let run_worker = || {
                        crate::contain::adopt(contain_scope, || match stop_ref {
                            Some(flag) => while_stoppable(flag, || f(worker_idx)),
                            None => f(worker_idx),
                        });
                    };
                    #[cfg(any(test, feature = "test-hooks"))]
                    crate::stamp::with_settled_through(settled, run_worker);
                    #[cfg(not(any(test, feature = "test-hooks")))]
                    run_worker();
                }));
                if let Err(payload) = outcome {
                    let mut guard = panic_slot
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if guard.is_none() {
                        *guard = Some(payload);
                    }
                }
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
    if let Some(payload) = first_panic
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        std::panic::resume_unwind(payload);
    }
}

/// Run `f` as if it were a pool job whose caller already stopped (tests of
/// the parse and scan engines that poll [`job_cancelled`]).
#[cfg(any(test, feature = "test-hooks"))]
pub fn run_as_cancelled_job<T: Default>(f: impl FnOnce() -> T) -> T {
    let cancel = Arc::new(AtomicBool::new(false));
    let previous = CURRENT_CANCEL.with(|slot| slot.replace(Some(Arc::clone(&cancel))));
    cancel.store(true, Ordering::Relaxed);
    let result = catch_unwind(AssertUnwindSafe(f)).unwrap_or_default();
    CURRENT_CANCEL.with(|slot| *slot.borrow_mut() = previous);
    result
}

#[cfg(test)]
mod tests;
