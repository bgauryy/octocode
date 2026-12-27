//! The parallel walk: per-worker retention of records and the walk driver.

use super::file_search::{FileSearcher, build_searcher};
use super::mode::{MatchWork, Mode, match_work, only_matching};
use super::state::{CollectResult, CollectState, FileRec, Held};
use super::visit::WalkScope;
use super::walk_rule::build_walk_builder;
use super::{
    DEFAULT_MAX_LINE_SEARCH_FILE_BYTES, DEFAULT_MAX_SEARCH_FILE_BYTES, TextSearchPathFilter,
};
use crate::error::Result;
use crate::types::{PatternSyntax, SearchContext, SourceValues, TextSearchOptions};
use grep_matcher::Matcher;
use grep_searcher::BinaryDetection;
use ignore::WalkState;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Per-worker collection buffer. Workers push into their own `Vec` and merge
/// into the shared state on drop, after `build_parallel().run()` finishes,
/// instead of taking a global mutex per matched file.
pub(super) struct WorkerRecs<'a> {
    pub(super) local: Vec<FileRec>,
    pub(super) state: &'a CollectState,
}

impl WorkerRecs<'_> {
    pub(super) fn push(&mut self, rec: FileRec) {
        self.state.record_kept(rec.submatches, rec.matched_lines);
        self.local.push(rec);
    }
}

impl Drop for WorkerRecs<'_> {
    fn drop(&mut self) {
        if self.local.is_empty() {
            return;
        }
        {
            let mut shared = self
                .state
                .recs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            shared.append(&mut self.local);
        }
    }
}

/// How a walk is stopped.
#[derive(Clone, Copy)]
pub(super) struct WalkControl<'a> {
    /// Caller cancellation, polled before every walk entry.
    pub(super) cancelled: &'a (dyn Fn() -> bool + Sync),
}

/// The largest file a search of `opts` opens.
pub(super) fn byte_ceiling(opts: &TextSearchOptions) -> u64 {
    opts.max_file_bytes
        .map(u64::from)
        .unwrap_or(if opts.multiline.unwrap_or(false) {
            DEFAULT_MAX_SEARCH_FILE_BYTES
        } else {
            DEFAULT_MAX_LINE_SEARCH_FILE_BYTES
        })
}

/// Run a parallel ignore walk + per-file search for a concrete matcher type,
/// writing into `state`. The walk stops at the next entry once `cancelled()`
/// returns true or `state.stop` is raised, as it is once what it keeps
/// passes `held`.
pub(super) fn collect<M: Matcher + Clone + Send + Sync>(
    opts: &TextSearchOptions,
    (matcher, terms): (&M, &[M]),
    mode: Mode,
    path_filter: Arc<dyn TextSearchPathFilter>,
    (state, held): (&CollectState, &Arc<Held>),
    control: WalkControl<'_>,
) -> Result<()> {
    let coord_scope = crate::search::trigram_index::enter_coord_scope();
    let coord_scope_id = coord_scope.id();
    let (walk_builder, scope) = walk_scope(opts, mode, state, control)?;
    let scope = &scope;
    if let Some(snapshot) = opts.walk_snapshot.as_deref()
        && !Path::new(&opts.path).is_file()
    {
        collect_from_snapshot(
            snapshot,
            scope,
            &*path_filter,
            (matcher, terms),
            mode,
            (state, held),
        );
        if let Some(store) = opts.index_store.as_deref() {
            store.flush();
        }
        return Ok(());
    }
    let worker = || {
        let path_filter = Arc::clone(&path_filter);
        let mut worker_recs = WorkerRecs {
            local: Vec::new(),
            state,
        };
        let mut files = file_searcher(scope, mode, (matcher, terms), (&state.stop, held));
        move |dent| {
            crate::search::trigram_index::with_coord_scope(coord_scope_id, || {
                scope.visit(dent, &*path_filter, &mut files, &mut worker_recs)
            })
        }
    };
    // A file root is one entry: the parallel walker would spawn its pool and
    // poll in idle 1 ms sleeps to search it, so it is searched on this thread.
    if Path::new(&opts.path).is_file() {
        let mut visit = worker();
        for dent in walk_builder.build() {
            if matches!(visit(dent), WalkState::Quit) {
                break;
            }
        }
    } else {
        walk_builder.build_parallel().run(|| Box::new(worker()));
    }
    scope.record_unreadable_ignore_files();
    if let Some(store) = opts.index_store.as_deref() {
        store.flush();
    }
    Ok(())
}

fn collect_from_snapshot<M: Matcher + Clone + Send + Sync>(
    snapshot: &crate::search::walk::WalkSnapshot,
    scope: &WalkScope<'_>,
    path_filter: &dyn TextSearchPathFilter,
    (matcher, terms): (&M, &[M]),
    mode: Mode,
    (state, held): (&CollectState, &Arc<Held>),
) {
    use crate::search::walk::{Probe, SkipReason, SnapshotStep};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let max_depth_usize = scope.opts.max_depth.map(|max| max as usize + 1);
    let mut candidates = Vec::new();
    let mut skip_deeper_than: Option<u32> = None;

    for step in snapshot.steps() {
        if scope.halted() {
            break;
        }
        if let Some(cut) = skip_deeper_than {
            if step.depth() > cut {
                continue;
            }
            skip_deeper_than = None;
        }
        let depth_usize = step.depth() as usize;
        if max_depth_usize.is_some_and(|max| depth_usize > max) {
            continue;
        }
        match step {
            SnapshotStep::Error { message, .. } => {
                state.record_error(message.to_string());
            }
            SnapshotStep::LeftOut {
                reason,
                rel_path,
                depth,
                is_dir,
                file_type,
                ..
            } => {
                let path = snapshot.resolve(rel_path);
                if *depth > 0 && scope.selection.prunes(&path, *is_dir) {
                    if *is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                match reason {
                    SkipReason::Ignored => path_filter.skipped_ignored(&path, *is_dir),
                    SkipReason::Hidden => path_filter.skipped_hidden(&path, *is_dir),
                    SkipReason::Pruned => {
                        let _ = path_filter.allows_entry(&path, *file_type);
                    }
                }
                if *is_dir {
                    skip_deeper_than = Some(*depth);
                }
            }
            SnapshotStep::Entry {
                rel_path,
                depth,
                file_type,
            } => {
                let path = snapshot.resolve(rel_path);
                let is_dir = file_type.is_some_and(|ft| ft.is_dir());
                if *depth > 0 && scope.selection.prunes(&path, is_dir) {
                    if is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                if !path_filter.allows_entry(&path, *file_type) {
                    if is_dir && *depth > 0 {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                scope.note_depth_cut(
                    Probe {
                        path: &path,
                        depth: depth_usize,
                        file_type: *file_type,
                    },
                    is_dir,
                );
                if max_depth_usize == Some(depth_usize) && is_dir {
                    skip_deeper_than = Some(*depth);
                    continue;
                }
                if file_type.is_some_and(|ft| ft.is_file()) {
                    candidates.push(path);
                } else if file_type.is_some_and(|ft| ft.is_symlink()) {
                    path_filter.skipped_symlink(&path);
                }
            }
        }
    }

    for msg in snapshot.unreadable_ignore_files() {
        state.record_error(msg.clone());
    }

    if candidates.is_empty() || scope.halted() {
        return;
    }

    let next = AtomicUsize::new(0);
    let workers = crate::cpu::host().share().min(candidates.len());
    struct StopOnUnwind<'a> {
        stop: &'a std::sync::atomic::AtomicBool,
        completed: bool,
    }
    impl Drop for StopOnUnwind<'_> {
        fn drop(&mut self) {
            if !self.completed {
                self.stop.store(true, Ordering::Relaxed);
            }
        }
    }
    if workers <= 1 {
        let run_single = || {
            let mut unwind_guard = StopOnUnwind {
                stop: &state.stop,
                completed: false,
            };
            let mut worker_recs = WorkerRecs {
                local: Vec::new(),
                state,
            };
            let mut files = file_searcher(scope, mode, (matcher, terms), (&state.stop, held));
            while let Some(path) = candidates.get(next.fetch_add(1, Ordering::Relaxed)) {
                if scope.halted() {
                    break;
                }
                scope.search_reported(state, path, path_filter, &mut files, &mut worker_recs);
            }
            unwind_guard.completed = true;
        };
        if let Err(panic) = crate::cpu::run_parallel(1, |_| run_single()) {
            panic.resume_unwind();
        }
        return;
    }

    let (order, known_stamps) =
        lpt_candidate_order_with_stamps(&candidates, workers, scope.opts.test_code.as_ref());
    let slots: Vec<OnceLock<SlotOutcome>> =
        (0..candidates.len()).map(|_| OnceLock::new()).collect();
    let run_worker = || {
        let mut unwind_guard = StopOnUnwind {
            stop: &state.stop,
            completed: false,
        };
        let worker_state = CollectState::new();
        let mut worker_recs = WorkerRecs {
            local: Vec::new(),
            state: &worker_state,
        };
        let mut files = file_searcher(scope, mode, (matcher, terms), (&state.stop, held));
        let mut seen_errors = 0u64;
        while let Some(&walk_idx) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            if scope.halted() {
                break;
            }
            let path = &candidates[walk_idx];
            let known_stamp = known_stamps.get(walk_idx).copied().flatten();
            if let Some(stamp) = scope.search_entry_stamped(
                &worker_state,
                path,
                known_stamp,
                &mut files,
                &mut worker_recs,
            ) {
                path_filter.searched(path, stamp);
            }
            let rec = worker_recs.local.pop().map(Box::new);
            let current_errors = worker_state.error_count.load(Ordering::Relaxed);
            let first_error = if current_errors > seen_errors {
                seen_errors = current_errors;
                worker_state
                    .first_error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                    .map(String::into_boxed_str)
            } else {
                None
            };
            if rec.is_some() || first_error.is_some() {
                let _ = slots[walk_idx].set(SlotOutcome { rec, first_error });
            }
        }
        let snapshot = worker_state.snapshot();
        unwind_guard.completed = true;
        snapshot
    };
    let worker_snapshots = match crate::cpu::run_parallel(workers, |_| run_worker()) {
        Ok(snapshots) => snapshots,
        Err(panic) => panic.resume_unwind(),
    };
    for snapshot in worker_snapshots {
        merge_worker_snapshot(state, snapshot);
    }
    assemble_walk_order_slots(state, slots);
}

struct SlotOutcome {
    rec: Option<Box<FileRec>>,
    first_error: Option<Box<str>>,
}

/// Longest-processing-time-first execution order over `candidates`: larger
/// files run first so a late multi-megabyte file never becomes a single-worker
/// tail straggler, while equal-sized files keep their ascending walk index.
#[cfg(test)]
fn lpt_candidate_order(candidates: &[PathBuf], workers: usize) -> Vec<usize> {
    lpt_candidate_order_with_stamps(candidates, workers, None).0
}

fn lpt_candidate_order_with_stamps(
    candidates: &[PathBuf],
    workers: usize,
    test_code: Option<&crate::types::TestCodeScope>,
) -> (Vec<usize>, Vec<Option<crate::stamp::SourceStamp>>) {
    let len = candidates.len();
    let mut order: Vec<usize> = (0..len).collect();
    if len <= 1 {
        return (order, Vec::new());
    }
    let stats = candidate_stats(candidates, workers, test_code);
    order.sort_unstable_by(|&a, &b| {
        let size_a = stats.get(a).map_or(0, |(sz, _)| *sz);
        let size_b = stats.get(b).map_or(0, |(sz, _)| *sz);
        size_b.cmp(&size_a).then_with(|| a.cmp(&b))
    });
    let stamps = stats.into_iter().map(|(_, stamp)| stamp).collect();
    (order, stamps)
}

type CandidateStat = (u64, Option<crate::stamp::SourceStamp>);

fn candidate_stats(
    candidates: &[PathBuf],
    workers: usize,
    test_code: Option<&crate::types::TestCodeScope>,
) -> Vec<CandidateStat> {
    let stat_entry = |path: &Path| {
        if let Some(scope) = test_code {
            let test = (scope.unread_test_path)(path);
            let searched = if scope.keep_test {
                test || (scope.may_hold)(path)
            } else {
                !test
            };
            if !searched {
                return (0, None);
            }
        }
        std::fs::symlink_metadata(path).map_or((0, None), |meta| {
            let stamp = meta
                .file_type()
                .is_file()
                .then(|| crate::stamp::SourceStamp::of(&meta))
                .flatten();
            (meta.len(), stamp)
        })
    };
    if candidates.len() < 256 || workers <= 1 {
        return candidates.iter().map(|path| stat_entry(path)).collect();
    }
    let chunk_len = candidates.len().div_ceil(workers).max(1);
    let chunks: Vec<&[PathBuf]> = candidates.chunks(chunk_len).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::OnceLock<Vec<CandidateStat>>> = (0..chunks.len())
        .map(|_| std::sync::OnceLock::new())
        .collect();
    if let Err(panic) = crate::cpu::run_parallel(chunks.len().min(workers), |_| {
        while let Some((idx, chunk)) = {
            let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            chunks.get(idx).map(|chunk| (idx, *chunk))
        } {
            let _ = results[idx].set(chunk.iter().map(|path| stat_entry(path)).collect());
        }
    }) {
        panic.resume_unwind();
    }
    let mut out = Vec::with_capacity(candidates.len());
    for slot in results {
        if let Some(part) = slot.into_inner() {
            out.extend(part);
        }
    }
    out
}

fn merge_worker_snapshot(state: &CollectState, snapshot: CollectResult) {
    use std::sync::atomic::Ordering;

    state
        .files_searched
        .fetch_add(snapshot.files_searched, Ordering::Relaxed);
    state
        .masked_spans
        .fetch_add(snapshot.masked_spans, Ordering::Relaxed);
    state
        .bytes_searched
        .fetch_add(snapshot.bytes_searched, Ordering::Relaxed);
    state
        .files_matched
        .fetch_add(snapshot.files_matched, Ordering::Relaxed);
    state
        .submatches
        .fetch_add(snapshot.submatches, Ordering::Relaxed);
    state
        .matched_lines
        .fetch_add(snapshot.matched_lines, Ordering::Relaxed);
    if snapshot.size_skipped {
        state.size_skipped.store(true, Ordering::Relaxed);
    }
    for path in snapshot.binary_files {
        state.record_binary(Path::new(&path));
    }
    if snapshot.skipped_binary_count > 0 {
        state
            .skipped_binary_count
            .fetch_add(snapshot.skipped_binary_count, Ordering::Relaxed);
        let mut shared = state
            .skipped_binary_extensions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for group in snapshot.skipped_binary_extensions {
            let (count, names) = shared.entry(group.extension).or_default();
            *count = count.saturating_add(group.count);
            names.extend(group.names);
        }
    }
    state
        .depth_cut_dirs
        .fetch_add(snapshot.depth_cut_dirs, Ordering::Relaxed);
    if snapshot.cancelled {
        state.cancelled.store(true, Ordering::Relaxed);
    }
    state
        .error_count
        .fetch_add(u64::from(snapshot.error_count), Ordering::Relaxed);
    state
        .pattern_error_count
        .fetch_add(u64::from(snapshot.pattern_error_count), Ordering::Relaxed);
    state
        .changed_error_count
        .fetch_add(u64::from(snapshot.changed_error_count), Ordering::Relaxed);
    for grown in snapshot.grown_files {
        state.record_grown(Path::new(&grown.path), grown.bytes);
    }
    state
        .test_files_excluded
        .fetch_add(snapshot.test_code_excluded.files, Ordering::Relaxed);
    state.test_lines_excluded.fetch_add(
        u64::from(snapshot.test_code_excluded.lines),
        Ordering::Relaxed,
    );
}

fn assemble_walk_order_slots(state: &CollectState, slots: Vec<OnceLock<SlotOutcome>>) {
    let mut ordered_recs = Vec::new();
    let mut first_slot_error: Option<String> = None;
    for slot in slots {
        if let Some(outcome) = slot.into_inner() {
            if first_slot_error.is_none()
                && let Some(err) = outcome.first_error
            {
                first_slot_error = Some(err.into_string());
            }
            if let Some(rec) = outcome.rec {
                ordered_recs.push(*rec);
            }
        }
    }
    if let Some(err) = first_slot_error {
        let mut detail = state
            .first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if detail.is_none() {
            *detail = Some(err);
        }
    }
    if !ordered_recs.is_empty() {
        state
            .recs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(ordered_recs);
    }
}

/// The walker a search of `opts` runs and what every worker reads while it
/// visits, with walk-wide records in `state`.
pub(super) fn walk_scope<'a>(
    opts: &'a TextSearchOptions,
    mode: Mode,
    state: &'a CollectState,
    control: WalkControl<'a>,
) -> Result<(ignore::WalkBuilder, WalkScope<'a>)> {
    // The walk takes this call's share of the process CPU budget
    // (`walk_builder`, `cpu`); the result is put in its order afterwards.
    let (walk_builder, rule, selection) = build_walk_builder(opts)?;
    let spelled = super::rust_spelling(opts, &opts.pattern);
    let judge_gate = super::judge_gate::JudgeGate::of(opts, &spelled);
    let trigrams = if super::file_search::read_race_active() {
        None
    } else {
        let avoids_written = super::judge_gate::JudgeGate::pattern_avoids_written(opts, &spelled);
        crate::search::trigram_index::TrigramQuery::for_text_search(
            opts,
            &spelled,
            judge_gate.gates(),
            avoids_written,
        )
    };
    let term_set = super::mode::build_term_set(opts, mode);
    let scope = WalkScope {
        opts,
        rule: rule.map(Arc::new),
        selection,
        state,
        cancelled: Box::new(move || {
            let cancelled = (control.cancelled)();
            if cancelled {
                state
                    .cancelled
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            cancelled
        }),
        max_file_bytes: byte_ceiling(opts),
        keep_unmatched: mode == Mode::FilesWithoutMatch,
        judge_gate,
        trigrams,
        term_set,
        settle_now: crate::stamp::settle_clock(),
        drains: false,
        open_gate: None,
    };
    Ok((walk_builder, scope))
}

/// One worker's searchers for the files `scope` admits, stopped by `stop`,
/// which they raise once what they keep passes `held`. Clones `matcher` and
/// `terms` per worker so each worker thread owns its regex scratch `Pool` slot
/// without cross-thread mutex contention.
pub(super) fn file_searcher<'a, M: Matcher + Clone>(
    scope: &'a WalkScope<'_>,
    mode: Mode,
    (matcher, terms): (&M, &[M]),
    (stop, held): (&'a std::sync::atomic::AtomicBool, &'a Arc<Held>),
) -> FileSearcher<'a, M> {
    let opts = scope.opts;
    let only_matching = only_matching(opts);
    // only-matching emits bare spans; only-matching ignores context too.
    let context = if mode == Mode::Normal && !only_matching {
        opts.context
    } else {
        SearchContext::default()
    };
    FileSearcher {
        opts,
        matcher: matcher.clone(),
        searcher: build_searcher(opts, context, BinaryDetection::quit(b'\x00')),
        prefix_searcher: None,
        context,
        // `mode`/`only_matching` are invariant for the whole search.
        work: MatchWork {
            deferred_line: opts.values == SourceValues::Deferred
                && opts.syntax != PatternSyntax::Pcre2
                && context.is_empty()
                && !only_matching
                && !opts.multiline.unwrap_or(false),
            row_window: opts.row_window,
            ..match_work(mode, only_matching)
        },
        stop,
        held,
        // A stream's files finish when it is cancelled: what it read before
        // the cut is the same on every run.
        cancelled: (!scope.drains).then_some(&*scope.cancelled),
        terms: terms.to_vec(),
        term_set: scope.term_set.as_ref(),
        gate: &scope.judge_gate,
        read: super::file_search::ReadDigest::new(opts.values.hashed()),
    }
}

#[cfg(test)]
mod tests;
