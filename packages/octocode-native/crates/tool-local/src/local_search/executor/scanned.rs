//! The scan a page is cut from: the walk planned and run, or a stored scan
//! reused once it is proved to answer the query.
mod options;
pub(crate) mod streamed;

#[cfg(test)]
pub(crate) use options::{JUDGED_PATHS, test_held_limit};
pub(crate) use options::{judge, search_options};

use super::super::cursor::{fingerprint, malformed_snapshot, query_key, stale_snapshot};
use super::super::manifest::StoredValue;
use super::super::pattern::{check_file_type, check_pattern};
use super::super::verify::Redaction;

use super::super::local_search_query;
use octocode_contract_types::{ErrorCode, LocalSearchQuery};
use octocode_engine::search::text_search::{Pause, SearchWindow, Windowed, search_window};
use octocode_engine::types::TextSearchOptions;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
use std::sync::Arc;

/// A scan with what every later stage needs from it.
pub(crate) struct Scanned {
    pub(crate) validated: octocode_runtime_base::policy::path::ValidatedPath,
    pub(crate) parsed: octocode_engine::types::TextSearchResult,
    pub(crate) digests: ScanDigests,
    /// Chars one page's rows may take.
    pub(crate) page_budget: usize,
    /// The result's snapshot identity.
    pub(crate) identity: String,
    /// The query key `identity` was derived from.
    pub(crate) query_key: String,
    /// A stored scan's redaction to replay (see [`redact_scan`](crate::local_search::verify::redact_scan)).
    pub(crate) stored_redaction: Option<Arc<Redaction>>,
    /// What a stored scan's pages learned, or a fresh scan's empty set.
    pub(crate) learned: Arc<super::super::manifest::Learned>,
    /// A fresh walk offered for storage with the priced, unranked scan.
    pub(crate) reusable: Option<super::super::walked::Walked>,
    pub(crate) policy_key: String,
    /// What the walk left out: policy-withheld, ignored, default-excluded
    /// and hidden entries.
    pub(crate) skipped: Arc<octocode_runtime_base::policy::discovery::WalkSkips>,
    /// The search paused at its window's end; `parsed` holds no file then
    /// ([`super::super::window`]).
    pub(crate) paused: Option<Pause>,
    /// A stored scan read by page; `parsed` holds only its stats then.
    pub(crate) seek: Option<Arc<super::super::packed::Packed>>,
    /// `parsed` holds the files a traversal stream read for this page, not
    /// the scope ([`streamed`]); it stores nothing.
    pub(crate) stream: Option<streamed::StreamFacts>,
    /// Where the page's outlines outlive the process, when local results
    /// are saved.
    pub(crate) outlines: Option<Arc<super::super::SavedOutlines>>,
}

/// [`scan_resumed`] of a query that resumes no paused search.
#[cfg(test)]
pub(crate) fn scan_query(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    cancel: &impl CancellationCheck,
    (response_window, terms): (Option<usize>, Option<Vec<String>>),
) -> Result<Scanned, ToolError> {
    scan_resumed(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        query,
        (paths, octocode_runtime_base::security::SourceLimits::REAL),
        cancel,
        (response_window, terms),
        None,
        None,
        None,
    )
}

/// Plan and run the walk (or reuse its stored scan) and prove a cursor
/// still answers this query, judging each file at `limits`. `terms` are the `matchString` entries a
/// normalized query joined (see [`local_search_query::term_patterns`]):
/// a count view counts each. `resumed` is where a PCRE2 search paused by an
/// earlier window resumes ([`super::super::window::resumed`]).
pub(crate) fn scan_resumed(
    build: &str,
    query: &LocalSearchQuery,
    (paths, limits): (&PathPolicy, octocode_runtime_base::security::SourceLimits),
    cancel: &impl CancellationCheck,
    (response_window, terms): (Option<usize>, Option<Vec<String>>),
    resumed: Option<super::super::window::Resumed>,
    index_store: Option<Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>>,
    outlines: Option<Arc<super::super::SavedOutlines>>,
) -> Result<Scanned, ToolError> {
    if let Some(error) = malformed_snapshot(query) {
        return Err(error);
    }
    let validated = search_root(query, paths)?;
    let keep = octocode_tools_shared::test_code::Keep::of(local_search_query::test_code(query));
    let mut base = search_options(query, &validated.canonical);
    // The walk applies the call's own global ignore rules.
    base.global_ignore = paths.global_ignore();
    base.index_store = index_store;
    let verdicts =
        keep.map(|_| Arc::new(octocode_tools_shared::test_code::TestCodeIndex::new(paths)));
    let options = TextSearchOptions {
        terms,
        test_code: keep
            .zip(verdicts.clone())
            .map(|(keep, index)| octocode_tools_shared::test_code::text_scope(keep, index)),
        // Each file is judged at the sizes a read of it is.
        judge: Some(judge(limits)),
        ..base
    };
    check_pattern(query)?;
    check_file_type(query)?;
    let policy_key = paths.identity();
    // Pages are cut from serialized sizes so a page, with the row around
    // it, fits one response window. A traversal stream reads up to the
    // window less the row's fixed part; the page is then cut at the window
    // less the row as its scan measured it ([`entry_budget`]).
    let page_budget = octocode_runtime_base::response::page_windows::page_chars(
        response_window,
        ROW_BESIDE_LISTS_CHARS,
    );
    let query_key = query_key(query, &validated.canonical);
    if streamed::streams(query) {
        let output_root = if validated.canonical.is_file() {
            validated.canonical.parent().unwrap_or(&validated.canonical)
        } else {
            validated.canonical.as_path()
        };
        let ScanOutput {
            mut parsed,
            skipped,
            walked,
            stream,
            ..
        } = streamed::scan_stream(
            build,
            query,
            paths,
            options,
            cancel,
            (&query_key, output_root, page_budget),
            limits,
            outlines.as_ref(),
        )?;
        if let Some(verdicts) = verdicts.as_ref() {
            disclose_unread(&mut parsed.stats, &verdicts.unread());
        }
        if parsed.files.is_empty()
            && parsed.stats.files_searched.unwrap_or(0) == 0
            && parsed.stats.error_count.unwrap_or(0) > 0
        {
            return Err(unreadable_scope(&parsed.stats));
        }
        let identity = fingerprint(build, &query_key, &parsed.files, &parsed.stats);
        let page_budget = entry_budget(
            response_window,
            query,
            (&validated, paths),
            &parsed.stats,
            &skipped,
        )?;
        return Ok(Scanned {
            validated,
            parsed,
            digests: None,
            page_budget,
            identity,
            query_key,
            stored_redaction: None,
            learned: Arc::default(),
            reusable: walked,
            policy_key,
            skipped,
            paused: None,
            seek: None,
            stream,
            outlines,
        });
    }
    let window = super::super::window::window(query, resumed, (&query_key, &policy_key), cancel);
    let ScanOutput {
        mut parsed,
        digests,
        skipped,
        stored,
        mut walked,
        paused,
        seek,
        ..
    } = scan_in(query, paths, options, &policy_key, cancel, window)?;
    // What a `testCode` scope's verdicts read, a parent module outside this
    // root too, proves a stored scan as the walk's ignore inputs do, past what
    // the walk already stamps.
    if let (Some(walked), Some(verdicts)) = (&mut walked, verdicts.as_ref()) {
        let stamped = walked
            .entries
            .iter()
            .chain(walked.taken.iter().map(|(path, _)| path))
            .collect::<std::collections::HashSet<_>>();
        let watched = verdicts
            .watched()
            .into_iter()
            .filter(|path| !stamped.contains(path))
            .collect::<Vec<_>>();
        walked.rules.extend(watched);
    }
    // A verdict that needed a file it could not read is unproven: the row
    // says so as for any other path it could not read.
    if let Some(verdicts) = verdicts.as_ref() {
        disclose_unread(&mut parsed.stats, &verdicts.unread());
    }
    // A stored scan was stored under the snapshot derived from its query
    // key and its unchanged collected result: a query with the same key
    // derives that snapshot again, so only another key needs the digest.
    let (identity, stored_redaction, learned) = match (stored, local_search_query::snapshot(query))
    {
        (Some(stored), Some(snapshot)) if stored.query_key == query_key => {
            (snapshot.to_owned(), stored.redaction, stored.learned)
        }
        (Some(_), Some(_)) => return Err(stale_snapshot(query)),
        _ => (
            fingerprint(build, &query_key, &parsed.files, &parsed.stats),
            None,
            Arc::default(),
        ),
    };
    // A cached scan is checked too: its identity comes from the submitted
    // query's key, so a cursor reused with different search semantics never
    // serves the old query's matches.
    if local_search_query::snapshot(query).is_some_and(|expected| expected != identity) {
        return Err(stale_snapshot(query));
    }
    let page_budget = entry_budget(
        response_window,
        query,
        (&validated, paths),
        &parsed.stats,
        &skipped,
    )?;
    Ok(Scanned {
        validated,
        parsed,
        digests,
        page_budget,
        identity,
        query_key,
        stored_redaction,
        learned,
        reusable: walked,
        policy_key,
        skipped,
        paused,
        seek,
        stream: None,
        outlines,
    })
}

/// Chars a localSearch row takes besides its file entries and the lists its
/// scan decides: stats, repository, pagination, continuation, related call,
/// hints and short warnings. Rows of hits measured 281 to 561 such chars;
/// this bounds them with room to spare.
const ROW_BESIDE_LISTS_CHARS: usize = 1_000;

/// [`entry_budget`] of a scope whose walk skipped nothing and whose
/// warnings name no file: the budget a test fixture's pages fill.
#[cfg(test)]
pub(crate) fn plain_entry_budget(window: usize) -> usize {
    octocode_runtime_base::response::page_windows::page_chars(Some(window), ROW_BESIDE_LISTS_CHARS)
}

/// Chars a page's file entries may take: the response window less the row
/// around them, its fixed part bounded ([`ROW_BESIDE_LISTS_CHARS`]) and the
/// lists its scan decided measured: the `skippedPaths` a first page
/// discloses and the warnings that name files.
fn entry_budget(
    response_window: Option<usize>,
    query: &LocalSearchQuery,
    (validated, paths): (
        &octocode_runtime_base::policy::path::ValidatedPath,
        &PathPolicy,
    ),
    scanned: &octocode_engine::types::TextSearchStats,
    skipped: &octocode_runtime_base::policy::discovery::WalkSkips,
) -> Result<usize, ToolError> {
    let root = &validated.canonical;
    let output_root = if root.is_file() {
        root.parent().unwrap_or(root)
    } else {
        root.as_path()
    };
    let skipped_chars = super::super::leads::Found {
        query,
        root,
        scanned,
        skipped,
        walk_complete: true,
        empty: false,
    }
    .skipped_paths_chars(paths)?;
    let reserve = ROW_BESIDE_LISTS_CHARS
        + skipped_chars
        + super::super::coverage::listed_warning_chars(scanned, output_root);
    Ok(octocode_runtime_base::response::page_windows::page_chars(
        response_window,
        reserve,
    ))
}

/// Counts as failed paths the Rust files a `testCode` verdict could not read.
fn disclose_unread(
    stats: &mut octocode_engine::types::TextSearchStats,
    unread: &[std::path::PathBuf],
) {
    let Some(note) = octocode_tools_shared::test_code::unread_note(unread) else {
        return;
    };
    let count = octocode_engine::num::saturating_u32(unread.len());
    stats.error_count = Some(stats.error_count.unwrap_or(0).saturating_add(count));
    stats.first_error.get_or_insert(note);
}

/// The search root under the path policy; a missing one is not-found
/// (exit 3), not an I/O failure, and leads to a tree of its nearest
/// existing parent, where a typo's siblings show.
pub(crate) fn search_root(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
) -> Result<octocode_runtime_base::policy::path::ValidatedPath, ToolError> {
    paths
        .validate(local_search_query::path(query))
        .map_err(|error| {
            let requested = local_search_query::path(query);
            let mut error = octocode_tools_shared::clone_scope::sparse_miss::outside_checkout(
                ToolError::root_policy(error, requested, paths),
                requested,
                paths,
            );
            if error.code == ErrorCode::NotFound
                && let Some(call) = glob_search(query, paths)
            {
                error.calls = Some(Box::new(serde_json::json!({"glob":call})));
            }
            error
        })
}

/// Split at the first missing component so existing names such as
/// `[slug]` stay literal. A matching directory selects its descendants.
fn glob_search(query: &LocalSearchQuery, paths: &PathPolicy) -> Option<serde_json::Value> {
    use octocode_engine::search::glob;
    use std::path::Path;
    if !local_search_query::include(query).is_empty() {
        return None;
    }
    let requested = Path::new(local_search_query::path(query));
    let (parent, root) = requested.ancestors().skip(1).find_map(|parent| {
        let root = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        paths.validate(root).ok().map(|p| (parent, p.canonical))
    })?;
    let suffix = requested.strip_prefix(parent).ok()?;
    if !root.is_dir() || !suffix.iter().next()?.to_str()?.contains(glob::GLOB_META) {
        return None;
    }
    let pattern = suffix.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
    let include = [format!("/{pattern}"), format!("/{pattern}/**")];
    glob::compile(&root, &include, &[]).ok()?;
    super::super::leads::restart_lead(query, serde_json::json!({"path":root,"include":include}))
        .ok()
}

/// A scan and the digests of its matched files when it was stored.
pub(crate) type ScanDigests =
    Option<Arc<std::collections::HashMap<std::path::PathBuf, super::super::sources::Digest>>>;

/// A walk's matches, the stored digests a reused scan must still hash to,
/// and what the walk left out.
pub(crate) struct ScanOutput {
    pub(crate) parsed: octocode_engine::types::TextSearchResult,
    pub(crate) digests: ScanDigests,
    pub(crate) skipped: Arc<octocode_runtime_base::policy::discovery::WalkSkips>,
    /// What was stored with a reused scan: its query key, redaction and
    /// what its pages learned.
    pub(crate) stored: Option<StoredDerived>,
    /// What a fresh walk searched; `None` for a reused scan or a paused one.
    pub(crate) walked: Option<super::super::walked::Walked>,
    /// The search paused at its window's end.
    pub(crate) paused: Option<Pause>,
    /// A stored scan read by page (see [`Scanned::seek`]).
    pub(crate) seek: Option<Arc<super::super::packed::Packed>>,
    /// A traversal stream's place in the walk (see [`Scanned::stream`]).
    pub(crate) stream: Option<streamed::StreamFacts>,
}

/// What a stored scan's fresh page derived from it.
pub(crate) struct StoredDerived {
    pub(crate) query_key: String,
    pub(crate) redaction: Option<Arc<Redaction>>,
    pub(crate) learned: Arc<super::super::manifest::Learned>,
}

/// The matches: a continuation reuses its page-1 scan instead of walking
/// the tree again. A stored scan is reused only under the path policy that
/// produced it; the snapshot comparison then proves it answers this query.
/// The walk admitted each matched path under the read policy; a page checks
/// again each file it reads or shows (see [`shape_page`]).
#[cfg(test)]
pub(crate) fn scan(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    options: TextSearchOptions,
    policy_key: &str,
    cancel: &impl CancellationCheck,
) -> Result<ScanOutput, ToolError> {
    scan_in(
        query,
        paths,
        options,
        policy_key,
        cancel,
        SearchWindow::default(),
    )
}

/// `scan` in `window`: a fresh PCRE2 walk may pause at its end.
pub(crate) fn scan_in(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    options: TextSearchOptions,
    policy_key: &str,
    cancel: &impl CancellationCheck,
    window: SearchWindow,
) -> Result<ScanOutput, ToolError> {
    let mut seek = None;
    let (parsed, digests, withheld, derived, walked, paused) = if let Some(snapshot) =
        local_search_query::snapshot(query)
        && let Some(stored) =
            super::super::manifest::get_checked(snapshot, policy_key, &|| cancel.check().is_err())
    {
        let derived = StoredDerived {
            query_key: stored.query_key,
            redaction: stored.redaction,
            learned: stored.learned,
        };
        let parsed = match stored.value {
            StoredValue::Whole(parsed) => *parsed,
            StoredValue::Seek(packed) => {
                let stats = packed.stats().clone();
                seek = Some(packed);
                octocode_engine::types::TextSearchResult {
                    files: Vec::new(),
                    stats,
                }
            }
        };
        (
            parsed,
            Some(stored.digests),
            stored.skipped,
            Some(derived),
            None,
            None,
        )
    } else {
        let mut options = options;
        let root = std::path::PathBuf::from(&options.path);
        let defaults = local_search_query::default_excludes(query);
        let ignore_rules = local_search_query::include_ignored(query) != Some(true);
        let mut replayed_snapshot = None;
        if options.walk_snapshot.is_none()
            && options.syntax != octocode_engine::types::PatternSyntax::Pcre2
            && root.is_dir()
            && let Ok(obtained) = octocode_tools_shared::workspace_walk::obtain_snapshot(
                &root,
                paths,
                options.ignore,
                defaults,
                options.include.as_deref().unwrap_or_default(),
                &|| cancel.check().is_err(),
            )
        {
            if let octocode_tools_shared::workspace_walk::ObtainedSnapshot::Replayed(ref snapshot) =
                obtained
            {
                replayed_snapshot = Some(Arc::clone(snapshot));
            }
            options.walk_snapshot = Some(obtained.into_arc());
        }
        let walk = Arc::new(
            octocode_runtime_base::policy::discovery::WalkAdmission::search(
                paths.clone(),
                root.clone(),
                defaults,
                options.include.as_deref().unwrap_or_default(),
            ),
        );
        let max_recorder_weight = octocode_engine::memory::MEMORY.limit();
        let recorder = Arc::new(
            super::super::walked::Recorder::new(
                Arc::clone(&walk),
                paths.clone(),
                std::path::PathBuf::from(&options.path),
                ignore_rules && replayed_snapshot.is_none(),
                max_recorder_weight,
            )
            .with_file_globs(
                options.include.as_deref().unwrap_or_default(),
                options.exclude.as_deref().unwrap_or_default(),
            ),
        );
        let windowed = search_window(
            options,
            recorder.clone(),
            &|| cancel.check().is_err(),
            window,
        )
        .map_err(|error| engine_error(query, &error, root.is_file()))?;
        let skipped = Arc::new(walk.skipped());
        match windowed {
            Windowed::Whole(parsed) => {
                let mut walked = recorder.walked();
                if ignore_rules && let Some(snapshot) = replayed_snapshot.as_deref() {
                    populate_replayed_ignore_inputs(
                        &mut walked,
                        snapshot,
                        paths,
                        max_recorder_weight,
                    );
                }
                (parsed, None, skipped, None, Some(walked), None)
            }
            Windowed::Paused(pause) => (
                octocode_engine::types::TextSearchResult {
                    files: Vec::new(),
                    stats: octocode_engine::types::TextSearchStats::default(),
                },
                None,
                skipped,
                None,
                None,
                Some(pause),
            ),
        }
    };
    cancel.check().map_err(ToolError::cancelled)?;
    if paused.is_none()
        && seek.is_none()
        && parsed.files.is_empty()
        && parsed.stats.files_searched.unwrap_or(0) == 0
        && parsed.stats.error_count.unwrap_or(0) > 0
    {
        return Err(unreadable_scope(&parsed.stats));
    }
    Ok(ScanOutput {
        parsed,
        digests,
        skipped: withheld,
        stored: derived,
        walked,
        paused,
        seek,
        stream: None,
    })
}

/// A failed search as the tool reports it: a malformed glob or file type is
/// caller input; a scan past the held bound is refused with the calls that
/// answer within it.
pub(crate) fn engine_error(
    query: &LocalSearchQuery,
    error: &octocode_engine::error::Error,
    one_file: bool,
) -> ToolError {
    if matches!(
        error.kind(),
        octocode_engine::error::ErrorKind::ResourceExhausted
    ) {
        return held_past_budget(query, error, one_file);
    }
    ToolError::engine(error)
}

/// A scan whose matches passed the process memory budget before it ended:
/// every order ranks the whole scope and every page is cut from the whole
/// result, so no page of it is shown (none would be complete). It is
/// refused with the calls that answer within the budget. A `one_file` scope
/// is read in pages by localFetch (its count and listing would only name
/// the same file, whose search is this refusal). A directory gets the same
/// search as per-file counts, which keep no rows (from a row view), and a
/// listing of the scope to split it by.
fn held_past_budget(
    query: &LocalSearchQuery,
    error: &octocode_engine::error::Error,
    one_file: bool,
) -> ToolError {
    use crate::local_search::{layout::list_view, leads};
    let mut calls = serde_json::Map::new();
    let hint = if one_file {
        calls.insert(
            "readFile".into(),
            octocode_runtime_base::response::result::Continuation::related(
                octocode_runtime_base::id::ToolId::LocalFetch,
                serde_json::json!({"path": local_search_query::path(query)}),
            )
            .build(),
        );
        ONE_FILE_HINT.to_owned()
    } else {
        if !list_view(local_search_query::view(query))
            && let Ok(lead) = leads::count_lead(query)
        {
            calls.insert("viewFileCount".into(), lead);
        }
        if let Some(lead) = leads::scope_listing(query, true) {
            calls.insert("listScope".into(), lead);
        }
        directory_hint(
            calls.contains_key("viewFileCount"),
            calls.contains_key("listScope"),
        )
    };
    ToolError {
        hints: vec![hint],
        calls: (!calls.is_empty()).then(|| Box::new(serde_json::Value::Object(calls))),
        ..ToolError::new(
            ErrorCode::ScopeTooBroad,
            format!(
                "The search was refused: {error}; every order ranks the whole scope, so no page is cut from a partial scan."
            ),
        )
    }
}

/// The refusal hint for a one-file scope, whose only lead is its read.
const ONE_FILE_HINT: &str = "Nothing was shown: read the file in pages or narrow the pattern.";

/// The refusal hint for a directory scope, naming only the leads offered: a
/// per-file count (`counted`) and a listing of the scope (`listed`), without assuming
/// a listing tool is enabled in this session.
fn directory_hint(counted: bool, listed: bool) -> String {
    let leads = match (counted, listed) {
        (true, true) => "use per-file counts, split the scope by directory, or ",
        (true, false) => "use per-file counts or ",
        (false, true) => "split the scope by directory or ",
        (false, false) => "",
    };
    format!("Nothing was shown: {leads}narrow path, -g or the pattern.")
}

/// Every candidate failed before it could be searched: there is no evidence,
/// so this is an execution failure, not an empty result.
pub(crate) fn unreadable_scope(stats: &octocode_engine::types::TextSearchStats) -> ToolError {
    let count = stats.error_count.unwrap_or(0);
    let first = stats.first_error.as_deref().unwrap_or("unknown error");
    // Every file was readable; the regex failed in each (a backtracking or
    // JIT-stack limit): the pattern, not the scope, needs the change.
    if stats.pattern_error_count == Some(count) {
        return ToolError {
            hints: vec![
                "The pattern needs the change: drop -P (the default engine does not backtrack), or simplify nested repetition."
                    .to_owned(),
            ],
            ..ToolError::new(
                ErrorCode::InvalidPattern,
                format!(
                    "The regex hit the engine's matching limit in every file ({count}; first: {first})."
                ),
            )
        };
    }
    // Every file kept changing while it was read (rewritten, or written
    // without a pause a read of it fits in): no access or input is wrong.
    if stats.changed_error_count == Some(count) {
        // Each error names its file, then why ([`octocode_engine::text::changed_while_read`]).
        let why = format!(": {}", octocode_engine::text::changed_while_read());
        let first = first.strip_suffix(&why).unwrap_or(first);
        let changed = if count == 1 {
            format!("{first} kept changing while it was read")
        } else {
            format!("{count} files kept changing while they were read (first: {first})")
        };
        return ToolError {
            hints: vec![octocode_engine::text::CHANGING_HINT.to_owned()],
            ..ToolError::new(
                ErrorCode::FileAccessFailed,
                format!("No file under the search path could be read: {changed}."),
            )
        };
    }
    ToolError {
        ..ToolError::new(
            ErrorCode::FileAccessFailed,
            format!(
                "No file under the search path could be read ({count} failure(s); first: {first})."
            ),
        )
    }
}

/// Reconstructs the ignore-file, nested-repository, and repository-marker
/// watch dependencies of `walked` directly from a proven [`octocode_engine::types::WalkSnapshot`]
/// without re-statting every directory for absent ignore files.
fn populate_replayed_ignore_inputs(
    walked: &mut super::super::walked::Walked,
    snapshot: &octocode_engine::types::WalkSnapshot,
    paths: &PathPolicy,
    max_weight: usize,
) {
    walked.markers = octocode_tools_shared::page_memo::repository_markers(&walked.root);
    let mut rules: std::collections::BTreeSet<std::path::PathBuf> =
        octocode_engine::search::walk::external_ignore_inputs_with(
            &walked.root,
            paths.global_ignore(),
        )
        .into_iter()
        .collect();
    rules.extend(walked.rules.drain(..));

    let entered_dirs: std::collections::HashSet<&std::path::Path> = snapshot
        .dirs()
        .iter()
        .map(std::path::PathBuf::as_path)
        .collect();
    let admitted_dirs: std::collections::HashSet<std::path::PathBuf> = if walked.oversize {
        std::iter::once(walked.root.clone()).collect()
    } else {
        walked
            .entries
            .iter()
            .filter(|path| entered_dirs.contains(path.as_path()))
            .cloned()
            .chain(std::iter::once(walked.root.clone()))
            .collect()
    };

    let mut weight: usize = walked
        .entries
        .iter()
        .map(|path| std::mem::size_of::<std::path::PathBuf>() + path.as_os_str().len())
        .sum();
    let mut ignore_entries = Vec::new();

    for step in snapshot.steps() {
        let (rel_path, file_type) = match step {
            octocode_engine::types::SnapshotStep::Entry {
                rel_path,
                file_type,
                ..
            }
            | octocode_engine::types::SnapshotStep::LeftOut {
                rel_path,
                file_type,
                ..
            } => (rel_path.as_ref(), *file_type),
            octocode_engine::types::SnapshotStep::Error { .. } => continue,
        };
        if rel_path.is_empty() {
            continue;
        }
        let rel = std::path::Path::new(rel_path);
        let Some(name) = rel.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let is_ignore = octocode_engine::search::walk::IGNORE_FILES.contains(&name);
        let is_git = name == ".git";
        if !is_ignore && !is_git {
            continue;
        }
        let parent = match rel.parent() {
            Some(p) if !p.as_os_str().is_empty() => snapshot.root().join(p),
            _ => walked.root.clone(),
        };
        if !admitted_dirs.contains(&parent) {
            continue;
        }
        if is_git {
            if parent != walked.root && parent.join(".git").exists() {
                rules.extend(octocode_engine::search::walk::external_ignore_inputs_with(
                    &parent,
                    paths.global_ignore(),
                ));
            }
            continue;
        }
        let ignore_path = snapshot.resolve(rel_path);
        if file_type.is_some_and(|ft| ft.is_file()) && paths.validate_read(&ignore_path).is_ok() {
            if !walked.oversize {
                let added =
                    std::mem::size_of::<std::path::PathBuf>() + ignore_path.as_os_str().len();
                weight = weight.saturating_add(added);
                if weight <= max_weight {
                    ignore_entries.push(ignore_path);
                } else {
                    walked.oversize = true;
                }
            }
        } else {
            walked.untracked = true;
        }
    }

    if walked.oversize {
        walked.entries.clear();
        walked.rules = rules.into_iter().collect();
    } else {
        walked.entries.extend(ignore_entries);
        walked.rules = rules.into_iter().collect();
    }
}

#[cfg(test)]
mod hint_tests;
#[cfg(test)]
mod tests;
