//! One chunk of a scan, its files started strictly in walk order, so a scan that
//! stops starting them inside a chunk has evaluated a contiguous prefix of it.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use super::super::ScanHold;
use super::outcome::GraphFactsScanOutcome;
use octocode_engine::contain::{Contained, Phase, catch, within};

/// `evaluate` of `entries` in parallel, each started only after every entry
/// before it, until `held` says the files finished already pass what the scan may
/// hold: the results of the entries started, in order. Which ones those are
/// depends on how the workers ran; the prefix they form always holds the file
/// where the running total in walk order first passes the limit, since it holds
/// every finished file. The first entry always starts, so a window whose
/// first file alone passes the budget still advances. The first error by walk
/// order wins, and no entry starts after one.
pub(super) fn in_walk_order<E: Sync, R: Send, X: Send>(
    entries: &[E],
    held: &(dyn Fn() -> bool + Sync),
    evaluate: impl Fn(&E) -> Result<R, X> + Sync,
) -> Result<Vec<R>, X> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let slots = entries
        .iter()
        .map(|_| Mutex::new(None))
        .collect::<Vec<Mutex<Option<Result<R, X>>>>>();
    let workers = octocode_engine::cpu::host()
        .share()
        .min(entries.len())
        .max(1);
    octocode_engine::deep_stack::run_parallel_on_deep_stack(workers, |_| {
        while !failed.load(Ordering::Relaxed) {
            // Once held, only the first entry may still start: claimed by
            // one exchange, so two workers cannot both see it unclaimed
            // and start the first two.
            let at = if held() {
                match next.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed) {
                    Ok(first) => first,
                    Err(_) => return,
                }
            } else {
                next.fetch_add(1, Ordering::Relaxed)
            };
            let Some(entry) = entries.get(at) else {
                return;
            };
            let result = evaluate(entry);
            failed.fetch_or(result.is_err(), Ordering::Relaxed);
            *slots[at]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        }
    });
    slots
        .into_iter()
        .map_while(|slot| {
            slot.into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
        .collect()
}

/// `evaluate` of `entries` in parallel, claimed in `order` (a permutation of
/// their indexes), for a chunk nothing stops inside: every entry runs, so the
/// order decides only which finish first, and the results come back in walk
/// order. Claiming the largest first keeps a large file claimed last from
/// holding the chunk's end while the other workers idle. The first error by
/// walk order wins, as in [`in_walk_order`]: once an entry fails, only the
/// entries before it in walk order still start.
pub(super) fn in_claim_order<E: Sync, R: Send, X: Send>(
    entries: &[E],
    order: &[usize],
    evaluate: impl Fn(&E) -> Result<R, X> + Sync,
) -> Result<Vec<R>, X> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let next = AtomicUsize::new(0);
    let first_failed = AtomicUsize::new(usize::MAX);
    let slots = entries
        .iter()
        .map(|_| Mutex::new(None))
        .collect::<Vec<Mutex<Option<Result<R, X>>>>>();
    let workers = octocode_engine::cpu::host()
        .share()
        .min(entries.len())
        .max(1);
    octocode_engine::deep_stack::run_parallel_on_deep_stack(workers, |_| {
        while let Some(&at) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            let Some(entry) = entries.get(at) else {
                continue;
            };
            if at > first_failed.load(Ordering::Relaxed) {
                continue;
            }
            let result = evaluate(entry);
            if result.is_err() {
                first_failed.fetch_min(at, Ordering::Relaxed);
            }
            *slots[at]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result);
        }
    });
    // Every entry before the first failure ran; none after it is read.
    slots
        .into_iter()
        .map_while(|slot| {
            slot.into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
        .collect()
}

/// The indexes of entries of `sizes` largest first, walk order among equals;
/// an entry of unknown size counts as empty.
pub(super) fn largest_first(sizes: impl ExactSizeIterator<Item = Option<u64>>) -> Vec<usize> {
    let sizes: Vec<u64> = sizes.map(|size| size.unwrap_or(0)).collect();
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_unstable_by(|&a, &b| sizes[b].cmp(&sizes[a]).then_with(|| a.cmp(&b)));
    order
}

/// A file's result, and what it adds to what the scan holds.
pub(super) type Weighed<T> = (usize, Option<GraphFactsScanOutcome<T>>);

/// The evaluation of a chunk of a scan holding `held` bytes of `limit`: each
/// file's result with what it adds to them. A scan that holds what it maps
/// ([`ScanHold`]) may stop inside the chunk, so its files start in walk order
/// ([`in_walk_order`]); one that holds nothing runs every file of the chunk,
/// claimed in `order` ([`in_claim_order`]). A panic in a file's own steps
/// (its read, decode, keep, extraction, mapping or weight) is that file's
/// result, `panicked` names it and the step it ran: the other files go on.
pub(super) fn weighed_chunk<E: Sync, T: Send, X: Send>(
    chunk: &[E],
    (held, limit): (usize, usize),
    (hold, order): (Option<&ScanHold<'_, T>>, &[usize]),
    evaluate: impl Fn(&E) -> Result<Option<GraphFactsScanOutcome<T>>, X> + Sync,
    panicked: impl Fn(&E, &Contained) -> GraphFactsScanOutcome<T> + Sync,
) -> Result<Vec<Weighed<T>>, X> {
    let finished = AtomicUsize::new(held);
    let weighed = |entry: &E| -> Result<Weighed<T>, X> {
        let weighed = catch(Phase::Extract, || -> Result<Weighed<T>, X> {
            let outcome = evaluate(entry)?;
            let weight = match (hold, &outcome) {
                (Some(hold), Some(GraphFactsScanOutcome::Entry(_, Some(value), _))) => {
                    within(Phase::Weigh, || (hold.weigh)(value))
                }
                _ => 0,
            };
            Ok((weight, outcome))
        })
        .unwrap_or_else(|panic| Ok((0, Some(panicked(entry, &panic)))))?;
        finished.fetch_add(weighed.0, Ordering::Relaxed);
        Ok(weighed)
    };
    if hold.is_none() && order.len() == chunk.len() {
        in_claim_order(chunk, order, weighed)
    } else {
        in_walk_order(chunk, &|| finished.load(Ordering::Relaxed) > limit, weighed)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WatchState {
    Running,
    Done,
}

struct StopWatch {
    state: Mutex<WatchState>,
    finished: Condvar,
    #[cfg(test)]
    timeouts: AtomicUsize,
}

/// Tells the watcher of [`watch_stop_with`] its work is over when dropped, also
/// when the work unwinds, so the scope never waits on it.
struct Done<'a>(&'a StopWatch);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        {
            *self
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = WatchState::Done;
        }
        self.0.finished.notify_all();
    }
}

pub(super) const STOP_POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// Run `work` while a scoped watcher raises `stopped` (and runs `on_stop`, e.g.
/// waking `ScanMemory` condvar waiters) once `stop` reports the scan cancelled,
/// so deep-stack jobs of the work stop with the scan.
pub(super) fn watch_stop_with<R>(
    stop: &octocode_engine::search::walk::Stop<'_>,
    stopped: &std::sync::Arc<AtomicBool>,
    on_stop: &(dyn Fn() + Sync),
    work: impl FnOnce() -> R,
) -> R {
    watch_stop_inner(stop, stopped, on_stop, work).0
}

#[cfg(test)]
pub(super) fn watch_stop<R>(
    stop: &octocode_engine::search::walk::Stop<'_>,
    stopped: &std::sync::Arc<AtomicBool>,
    work: &dyn Fn() -> R,
) -> R {
    watch_stop_inner(stop, stopped, &|| {}, work).0
}

#[cfg(test)]
pub(super) fn watch_stop_with_timeouts<R>(
    stop: &octocode_engine::search::walk::Stop<'_>,
    stopped: &std::sync::Arc<AtomicBool>,
    work: &dyn Fn() -> R,
) -> (R, usize) {
    watch_stop_inner(stop, stopped, &|| {}, work)
}

fn watch_stop_inner<R>(
    stop: &octocode_engine::search::walk::Stop<'_>,
    stopped: &std::sync::Arc<AtomicBool>,
    on_stop: &(dyn Fn() + Sync),
    work: impl FnOnce() -> R,
) -> (R, usize) {
    if stopped.load(Ordering::Relaxed) {
        on_stop();
        return (work(), 0);
    }
    let watch = StopWatch {
        state: Mutex::new(WatchState::Running),
        finished: Condvar::new(),
        #[cfg(test)]
        timeouts: AtomicUsize::new(0),
    };
    let out = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut guard = watch
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while *guard == WatchState::Running {
                drop(guard);
                if stop() {
                    stopped.store(true, Ordering::Relaxed);
                    on_stop();
                    return;
                }
                let next = watch
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if *next == WatchState::Done {
                    return;
                }
                let (next_guard, wait_res) = watch
                    .finished
                    .wait_timeout(next, STOP_POLL)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                #[cfg(test)]
                if wait_res.timed_out() {
                    watch.timeouts.fetch_add(1, Ordering::Relaxed);
                }
                #[cfg(not(test))]
                let _ = wait_res;
                guard = next_guard;
            }
        });
        let _done = Done(&watch);
        work()
    });
    #[cfg(test)]
    let timeouts = watch.timeouts.load(Ordering::Relaxed);
    #[cfg(not(test))]
    let timeouts = 0;
    (out, timeouts)
}

#[cfg(test)]
mod tests;
