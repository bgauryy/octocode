//! PCRE2 (`-P`) searches: the shared native matcher settings, the live-worker
//! concurrency bound, and the inline windowed driver backed by native PCRE2
//! limits (`match_limit`/`depth_limit`/`heap_limit` + bounded JIT stack) and
//! lock-free auto-callout cancellation.

use super::TextSearchPathFilter;
use super::mode::Mode;
use super::ordered::{Plan, Run, collect_ordered};
use super::window::{SearchWindow, Windowed};
use crate::error::{Error, Result};
use crate::search::pcre2_native::{CancelProbe, Pcre2Matcher, Pcre2MatcherBuilder, WindowDeadline};
use crate::types::TextSearchOptions;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// A PCRE2 builder with the settings every matcher we build shares: UTF and
/// Unicode properties, JIT when available, auto-callout for lock-free inline
/// cancellation, and native execution limits (`match_limit`, `depth_limit`,
/// `heap_limit`, and 1 MiB JIT stack cap).
pub(crate) fn pcre2_builder() -> Pcre2MatcherBuilder {
    let mut builder = Pcre2MatcherBuilder::new();
    builder
        .utf(true)
        .ucp(true)
        .jit_if_available(true)
        .auto_callout(true);
    builder
}

/// Maximum number of concurrent PCRE2 (`-P`) searches allowed in flight at
/// once (each may hold a 1 MiB JIT stack per worker).
pub(crate) const MAX_ACTIVE_PCRE2_WORKERS: usize = 8;

/// Live PCRE2 search slot count.
pub(crate) static ACTIVE_PCRE2_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Live extra inner PCRE2 search threads across all concurrent `-P` searches.
/// Bounded globally to `host_cores().saturating_sub(1)` so concurrent `-P`
/// searches never multiply into `MAX_ACTIVE_PCRE2_WORKERS * (1 + host_cores())`
/// threads while still allowing up to `MAX_ACTIVE_PCRE2_WORKERS` searches to
/// run concurrently without starving one another.
pub(crate) static ACTIVE_PCRE2_INNER_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Global cap on extra inner PCRE2 worker threads shared across all active
/// `-P` searches.
pub(crate) fn max_active_pcre2_inner_workers() -> usize {
    crate::cpu::host_cores().saturating_sub(1)
}

/// Reserve a worker slot if the live count is below `max`. Returns false when
/// saturated (leaving the counter unchanged). Lock-free and pure so the bound is
/// directly unit-testable without driving a real catastrophic regex.
pub(crate) fn try_acquire_worker_slot(counter: &AtomicUsize, max: usize) -> bool {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        if current >= max {
            return false;
        }
        match counter.compare_exchange_weak(
            current,
            current + 1,
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => return true,
            Err(observed) => current = observed,
        }
    }
}

pub(crate) fn release_worker_slot(counter: &AtomicUsize) {
    counter.fetch_sub(1, Ordering::AcqRel);
}

/// Reserve up to `desired` additional PCRE2 worker slots while keeping the
/// live count within `max`. Returns the exact number of slots acquired
/// (`0..=desired`).
pub(crate) fn try_acquire_extra_worker_slots(
    counter: &AtomicUsize,
    desired: usize,
    max: usize,
) -> usize {
    if desired == 0 {
        return 0;
    }
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let available = max.saturating_sub(current);
        let take = desired.min(available);
        if take == 0 {
            return 0;
        }
        match counter.compare_exchange_weak(
            current,
            current + take,
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => return take,
            Err(observed) => current = observed,
        }
    }
}

pub(crate) fn release_worker_slots(counter: &AtomicUsize, count: usize) {
    if count > 0 {
        counter.fetch_sub(count, Ordering::AcqRel);
    }
}

/// Releases the global PCRE2 worker slot when `search_pcre2` returns.
struct Pcre2WorkerSlot;

impl Drop for Pcre2WorkerSlot {
    fn drop(&mut self) {
        release_worker_slot(&ACTIVE_PCRE2_WORKERS);
    }
}

/// Run one window of a PCRE2 search inline ([`super::window`]).
///
/// Every PCRE2 match executes under native `match_limit`/`depth_limit`/`heap_limit`
/// plus a lock-free `PCRE2_AUTO_CALLOUT` hook wired to `cancelled`, `run.walk.stop`,
/// and (when using the monotonic clock) `window.ends`. No detached worker threads
/// are spawned: any scoped helper threads join cleanly before this function returns.
pub(super) fn search_pcre2(
    opts: TextSearchOptions,
    mode: Mode,
    (matcher, terms): (Pcre2Matcher, Vec<Pcre2Matcher>),
    path_filter: Arc<dyn TextSearchPathFilter>,
    cancelled: &(dyn Fn() -> bool + Sync),
    window: SearchWindow,
) -> Result<Windowed> {
    if !try_acquire_worker_slot(&ACTIVE_PCRE2_WORKERS, MAX_ACTIVE_PCRE2_WORKERS) {
        return Err(Error::new(
            "Too many concurrent PCRE2 (-P) searches are in flight; retry shortly, or use regexEngine:\"literal\"/the default engine.",
        ));
    }
    let _slot = Pcre2WorkerSlot;

    let SearchWindow {
        ends,
        clock,
        resume,
    } = window;
    // Only poll `ends` inside the PCRE2 callout when the window uses the real
    // monotonic clock; injected test clocks advance per committed file and must
    // only be polled at commit boundaries.
    let monotonic_ends = clock.is_none().then_some(ends).flatten();
    let plan = Plan {
        ends,
        clock: clock.unwrap_or_else(|| Arc::new(Instant::now)),
        resume,
    };
    let run = Run::new(opts.max_held_bytes);
    let probe = CancelProbe {
        stop: Some(&run.walk.stop),
        cancelled_flag: Some(&run.walk.cancelled),
        cancelled: Some(cancelled),
        window_deadline: monotonic_ends.map(|ends| WindowDeadline {
            ends,
            can_pause: &run.can_pause,
            deadline_hit: &run.deadline_hit,
        }),
        ..CancelProbe::default()
    };
    let cancellable_matcher = matcher.with_cancel(probe);
    let cancellable_terms: Vec<_> = terms.iter().map(|term| term.with_cancel(probe)).collect();

    collect_ordered(
        &opts,
        (&cancellable_matcher, &cancellable_terms),
        mode,
        path_filter,
        &run,
        cancelled,
        plan,
    )?;

    if run.held.exhausted() {
        run.cancel();
        return Err(run.held.refusal());
    }
    if cancelled() || run.walk.cancelled.load(Ordering::Relaxed) {
        run.cancel();
        return Ok(Windowed::Whole(run.whole(&opts, mode)));
    }
    if run.deadline_hit.load(Ordering::Acquire) {
        run.pause_now();
    }
    Ok(match run.paused() {
        Some(pause) => Windowed::Paused(pause),
        None => Windowed::Whole(run.whole(&opts, mode)),
    })
}
