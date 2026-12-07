//! Searching a folder: the walk searches files on its own threads, and the caller gets the
//! matches in batches until the search ends, hits its limit or is no longer wanted.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use grep_regex::RegexMatcher;
use grep_searcher::{BinaryDetection, SearcherBuilder};
use ignore::WalkState;

use crate::matcher::{Lines, matcher};
use crate::query::{MAX_MATCHES, Match, Query, SearchMetrics, Summary};
use crate::walk::{BATCH_SIZE, regular_file, walker_with_excludes};

/// Matches are handed over when the search has been quiet this long, and whenever
/// [`BATCH_SIZE`] are waiting.
const BATCH_EVERY: Duration = Duration::from_millis(40);
/// Cancellation poll cadence while waiting for incoming matches.
const CANCEL_POLL: Duration = Duration::from_millis(5);
/// Files whose matches may wait for the caller before the walk waits too.
const FILES_IN_FLIGHT: usize = 64;

static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);
static PEAK_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Number of parallel search walk workers currently running across the process.
pub fn active_workers() -> usize {
    ACTIVE_WORKERS.load(Ordering::Acquire)
}

/// Returns the peak concurrent search worker count since the last call and resets it to the
/// current active count.
pub fn take_peak_workers() -> usize {
    let cur = ACTIVE_WORKERS.load(Ordering::Acquire);
    PEAK_WORKERS.swap(cur, Ordering::AcqRel).max(cur)
}

struct WorkerGuard;

impl WorkerGuard {
    fn enter() -> Self {
        let now = ACTIVE_WORKERS.fetch_add(1, Ordering::AcqRel) + 1;
        PEAK_WORKERS.fetch_max(now, Ordering::AcqRel);
        Self
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        ACTIVE_WORKERS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
struct VisitCounters {
    before_cancel: AtomicUsize,
    after_cancel: AtomicUsize,
}

/// Searches `root`. `sink` gets the matches in batches as the search finds them, each file's
/// matches together; `cancelled` is asked while the search runs, also while it finds
/// nothing, and stops it when it says yes. A bad regular expression is an error; a file or
/// folder that cannot be read is skipped, as ripgrep skips it.
pub fn search(
    root: &Path,
    query: &Query,
    cancelled: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Vec<Match>),
) -> Result<Summary> {
    search_with_metrics(root, query, cancelled, sink).map(|(summary, _)| summary)
}

/// Searches `root` driven by an atomic cancellation flag shared directly with every walk
/// worker, returning [`Summary`] together with [`SearchMetrics`].
pub fn search_cancellable(
    root: &Path,
    query: &Query,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(Vec<Match>),
) -> Result<(Summary, SearchMetrics)> {
    run_search(
        root,
        query,
        Some(cancel),
        &|| cancel.load(Ordering::Acquire),
        sink,
    )
}

/// Searches `root` like [`search`], also returning [`SearchMetrics`].
pub fn search_with_metrics(
    root: &Path,
    query: &Query,
    cancelled: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Vec<Match>),
) -> Result<(Summary, SearchMetrics)> {
    run_search(root, query, None, cancelled, sink)
}

fn run_search(
    root: &Path,
    query: &Query,
    external_cancel: Option<&AtomicBool>,
    cancelled: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Vec<Match>),
) -> Result<(Summary, SearchMetrics)> {
    if query.text.is_empty() {
        let is_cancelled = cancelled();
        return Ok((
            Summary {
                matches: 0,
                more: false,
                cancelled: is_cancelled,
            },
            SearchMetrics {
                remaining_workers: active_workers(),
                ..SearchMetrics::default()
            },
        ));
    }
    let matcher = matcher(query)?;
    if !root.is_dir() {
        bail!("{} is not a folder", root.display());
    }

    let local_stop = Arc::new(AtomicBool::new(false));
    let visits = Arc::new(VisitCounters::default());
    let (files, incoming) = sync_channel::<Vec<Match>>(FILES_IN_FLIGHT);

    // Scoped only when `external_cancel` is borrowed, else joined after `incoming` drops so
    // no blocked `files.send` can stall worker shutdown.
    std::thread::scope(|scope| {
        let root_buf = root.to_owned();
        let excludes = query.exclude_globs.clone();
        let stop_ref = Arc::clone(&local_stop);
        let visits_ref = Arc::clone(&visits);
        let walk_handle = scope.spawn(move || {
            walk_and_search(
                &root_buf,
                &excludes,
                &matcher,
                &stop_ref,
                external_cancel,
                &visits_ref,
                &files,
            );
        });

        let summary = gather(&incoming, cancelled, sink);
        let stop_started = Instant::now();
        local_stop.store(true, Ordering::Release);
        drop(incoming);
        let _ = walk_handle.join();
        let worker_stop_time = stop_started.elapsed();
        let metrics = SearchMetrics {
            visited_before_cancel: visits.before_cancel.load(Ordering::Acquire),
            visited_after_cancel: visits.after_cancel.load(Ordering::Acquire),
            worker_stop_time,
            remaining_workers: active_workers(),
        };
        Ok((summary, metrics))
    })
}

/// Hands the matches of `incoming` to `sink` in batches until the senders are done, the
/// limit is reached or `cancelled` says yes, which it is asked at least every
/// [`CANCEL_POLL`], also while nothing arrives.
fn gather(
    incoming: &Receiver<Vec<Match>>,
    cancelled: &dyn Fn() -> bool,
    sink: &mut dyn FnMut(Vec<Match>),
) -> Summary {
    let mut summary = Summary {
        matches: 0,
        more: false,
        cancelled: false,
    };
    let mut batch = Vec::new();
    let mut quiet_since = Instant::now();
    loop {
        if cancelled() {
            summary.cancelled = true;
            break;
        }
        match incoming.recv_timeout(CANCEL_POLL) {
            Ok(mut found) => {
                let room = MAX_MATCHES - summary.matches;
                if found.len() > room {
                    found.truncate(room);
                    summary.more = true;
                }
                summary.matches += found.len();
                batch.append(&mut found);
                quiet_since = Instant::now();
                if batch.len() >= BATCH_SIZE {
                    sink(std::mem::take(&mut batch));
                }
                if summary.more {
                    break;
                }
            }
            // Quiet long enough: hand over what there is.
            Err(RecvTimeoutError::Timeout) => {
                if !batch.is_empty() && quiet_since.elapsed() >= BATCH_EVERY {
                    sink(std::mem::take(&mut batch));
                }
            }
            // Every walking thread has finished.
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if !batch.is_empty() {
        sink(batch);
    }
    summary
}

#[inline]
fn is_stopped(local: &AtomicBool, external: Option<&AtomicBool>) -> bool {
    local.load(Ordering::Acquire) || external.is_some_and(|flag| flag.load(Ordering::Acquire))
}

/// The walk of one search: each walking thread searches the files it meets and sends each
/// file's matches as one message.
fn walk_and_search(
    root: &Path,
    exclude_globs: &[String],
    matcher: &RegexMatcher,
    stop: &AtomicBool,
    external_cancel: Option<&AtomicBool>,
    visits: &VisitCounters,
    files: &SyncSender<Vec<Match>>,
) {
    let searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::quit(0))
        .line_number(true)
        .build();
    walker_with_excludes(root, exclude_globs)
        .build_parallel()
        .run(|| {
            let _worker = WorkerGuard::enter();
            let (matcher, mut searcher, files) = (matcher.clone(), searcher.clone(), files.clone());
            Box::new(move |entry| {
                if is_stopped(stop, external_cancel) {
                    return WalkState::Quit;
                }
                let Some(path) = entry
                    .ok()
                    .as_ref()
                    .and_then(|entry| regular_file(entry, root))
                else {
                    return WalkState::Continue;
                };
                if is_stopped(stop, external_cancel) {
                    return WalkState::Quit;
                }
                let Ok(file) = File::open(root.join(&path)) else {
                    return WalkState::Continue;
                };
                if is_stopped(stop, external_cancel) {
                    visits.after_cancel.fetch_add(1, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                visits.before_cancel.fetch_add(1, Ordering::Relaxed);
                let mut lines = Lines {
                    matcher: &matcher,
                    path: &path,
                    found: Vec::new(),
                };
                // A read error ends this file only; what it matched before still counts.
                let reader = Stoppable {
                    file,
                    stop,
                    external_cancel,
                };
                let _ = searcher.search_reader(&matcher, reader, &mut lines);
                if !lines.found.is_empty() && files.send(lines.found).is_err() {
                    // The search returned: nobody wants more.
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });
}

/// A file read that ends early once the search is stopped, so that a large file is not
/// read to its end for nobody.
struct Stoppable<'a> {
    file: File,
    stop: &'a AtomicBool,
    external_cancel: Option<&'a AtomicBool>,
}

impl Read for Stoppable<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if is_stopped(self.stop, self.external_cancel) {
            return Ok(0);
        }
        self.file.read(buf)
    }
}

#[cfg(test)]
mod tests;
