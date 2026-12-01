//! The parallel walk: per-worker retention of records and the walk driver.

use super::file_search::{FileSearcher, build_searcher};
use super::file_terms::FileTerms;
use super::mode::{MatchWork, Mode, match_work, only_matching};
use super::state::{CollectState, FileRec, Held};
use super::visit::WalkScope;
use super::walk_rule::build_walk_builder;
use super::{
    DEFAULT_MAX_LINE_SEARCH_FILE_BYTES, DEFAULT_MAX_SEARCH_FILE_BYTES, TextSearchPathFilter,
};
use crate::error::Result;
use crate::types::{PatternSyntax, SearchContext, SearchSort, SourceValues, TextSearchOptions};
use grep_matcher::Matcher;
use grep_searcher::BinaryDetection;
use ignore::WalkState;
use std::path::Path;
use std::sync::Arc;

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
        crate::memory::release_freed_memory();
        return Ok(());
    }
    let worker = || {
        let path_filter = Arc::clone(&path_filter);
        let mut worker_recs = WorkerRecs {
            local: Vec::new(),
            state,
        };
        let mut files = file_searcher(scope, mode, (matcher, terms), (&state.stop, held));
        move |dent| scope.visit(dent, &*path_filter, &mut files, &mut worker_recs)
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
        // Worker threads drop their thread-local regex caches as `run` joins
        // them, after the last file's memory ticket already released.
        crate::memory::release_freed_memory();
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
    let run_worker = || {
        let mut worker_recs = WorkerRecs {
            local: Vec::new(),
            state,
        };
        let mut files = file_searcher(scope, mode, (matcher, terms), (&state.stop, held));
        while let Some(path) = candidates.get(next.fetch_add(1, Ordering::Relaxed)) {
            if scope.halted() {
                break;
            }
            scope.search_entry(state, path, &mut files, &mut worker_recs);
        }
    };
    if workers <= 1 {
        run_worker();
    } else {
        std::thread::scope(|s| {
            for _ in 1..workers {
                s.spawn(run_worker);
            }
            run_worker();
        });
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
        file_terms: FileTerms::new(opts),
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
            // A matchCount order ranks by occurrences in every view, so a
            // count-lines search counts them too.
            enumerate_submatches: mode != Mode::CountLines || opts.sort == SearchSort::MatchCount,
            ..match_work(mode, only_matching)
        },
        stop,
        held,
        // A stream's files finish when it is cancelled: what it read before
        // the cut is the same on every run.
        cancelled: (!scope.drains).then_some(&*scope.cancelled),
        copy: scope.file_terms.is_some(),
        terms: terms.to_vec(),
        term_set: scope.term_set.as_ref(),
        gate: &scope.judge_gate,
        read: super::file_search::ReadDigest::new(opts.values.hashed()),
    }
}
