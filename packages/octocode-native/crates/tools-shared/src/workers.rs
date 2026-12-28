//! How many threads one query's parallel work runs on: the core-count rule
//! every per-row fan-out in the runtime sizes itself by, so concurrent rows
//! and concurrent calls split the cores instead of each taking every core.
//!
//! Parallel item slices run on [`cpu::run_parallel`]'s persistent worker pool,
//! keeping per-thread scratch and parser caches warm across calls, while the
//! fact scan (`fact_scan/evaluate/ordered.rs`) runs bounded to [`cpu::host`]'s
//! share on the large-stack parser pool. `structureSearch` chunk matching
//! (`structural/files.rs`) queues on rayon's global pool.

use octocode_engine::cpu;

/// Threads for `items` independent jobs of one query: its share of the
/// process CPU budget ([`cpu::host`]; every running local row counts toward
/// it), at most `cap` (a workload's own ceiling, with its rationale beside
/// it) and `items`, at least one.
pub fn workers(items: usize, cap: Option<usize>) -> usize {
    cpu::host()
        .share()
        .min(cap.unwrap_or(usize::MAX))
        .min(items)
        .max(1)
}

/// `job` of every item, by item index, on `workers` persistent CPU pool workers
/// that each take the next undone item (the work per item varies widely). A
/// panicking job panics the caller. Returned in item order.
pub fn each_parallel<I, R: Send>(
    items: I,
    workers: usize,
    job: impl Fn(I::Item) -> R + Sync,
) -> Vec<R>
where
    I: IntoIterator,
    I::IntoIter: Send,
    I::Item: Send,
{
    let items = items.into_iter();
    if workers < 2 {
        return items.map(job).collect();
    }
    let aborted = std::sync::atomic::AtomicBool::new(false);
    let queue = std::sync::Mutex::new(items.enumerate());
    let next = || {
        if aborted.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next()
    };
    struct AbortOnUnwind<'a> {
        aborted: &'a std::sync::atomic::AtomicBool,
        completed: bool,
    }
    impl Drop for AbortOnUnwind<'_> {
        fn drop(&mut self) {
            if !self.completed {
                self.aborted
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    let batches = match cpu::run_parallel(workers, |_| {
        let mut guard = AbortOnUnwind {
            aborted: &aborted,
            completed: false,
        };
        let mut done = Vec::new();
        while let Some((index, item)) = next() {
            done.push((index, job(item)));
        }
        guard.completed = true;
        done
    }) {
        Ok(batches) => batches,
        Err(panic) => panic.resume_unwind(),
    };
    let mut done = batches.into_iter().flatten().collect::<Vec<_>>();
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, outcome)| outcome).collect()
}

/// [`each_parallel`] for fallible jobs: the outcomes in item order, or the
/// first error by item index among the jobs that ran. Once a job fails,
/// workers stop taking new items.
pub fn try_each_parallel<I, R: Send, E: Send>(
    items: I,
    workers: usize,
    job: impl Fn(I::Item) -> Result<R, E> + Sync,
) -> Result<Vec<R>, E>
where
    I: IntoIterator,
    I::IntoIter: Send,
    I::Item: Send,
{
    if workers < 2 {
        return items.into_iter().map(job).collect();
    }
    let failed = std::sync::atomic::AtomicBool::new(false);
    let mut items = items.into_iter();
    let pending = std::iter::from_fn(|| {
        if failed.load(std::sync::atomic::Ordering::Relaxed) {
            None
        } else {
            items.next()
        }
    });
    each_parallel(pending, workers, |item| {
        let outcome = job(item);
        if outcome.is_err() {
            failed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        outcome
    })
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests;
