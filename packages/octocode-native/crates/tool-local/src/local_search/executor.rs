mod projection;
mod relevance;
mod scanned;
mod settle;

use super::cursor::cursor;
use super::layout::{Layout, NamePricing, Walking};
use super::local_search_query;
use super::page_view::{PageView, StoredWindow};
use super::probes::Alternates;
use super::types::LocalSearchResult;
use super::verify::{
    CutOutlines, Outlines, PageScope, Redacted, Redaction, check_key_scans, outline_for_cut,
    redact_scan, validate_matched, verify_shown,
};
use octocode_contract_types::LocalSearchQuery;
use octocode_engine::types::TextSearchResult;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::security::ContentSecurity;
use projection::annotate_rows;
pub(super) use projection::order_files;
pub(crate) use relevance::WordCounts;
#[cfg(test)]
pub(super) use relevance::{
    forget_counts_under, fresh_counts_on_this_thread, hashed_candidates_on_this_thread,
    saved_counts_written,
};
#[cfg(test)]
pub(super) use scanned::scan;
#[cfg(test)]
pub(super) use scanned::scan_query;
#[cfg(test)]
pub(super) use scanned::search_options;
#[cfg(test)]
pub(super) use scanned::{JUDGED_PATHS, judge, test_held_limit};
pub(super) use scanned::{Scanned, scan_resumed, streamed};
pub(super) use settle::search_stats;
use settle::{Page, settle_row};
use std::sync::Arc;
use streamed::{WalkCut, walk_cut};

/// One localSearch row. A list `matchString` runs as the one regex query
/// that finds the same lines.
pub fn execute_local_search(
    build: &'static str,
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &impl CancellationCheck,
    response_window: Option<usize>,
) -> Result<LocalSearchResult, ToolError> {
    execute_local_search_with_index(
        build,
        query,
        paths,
        security,
        cancel,
        response_window,
        None,
        None,
    )
}

/// [`execute_local_search`] with the optional persistent stores: the
/// [`octocode_engine::search::trigram_index::IndexPersistence`] index and
/// the [`SavedOutlines`](super::SavedOutlines) enclosing names read.
pub fn execute_local_search_with_index(
    build: &'static str,
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &impl CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>>,
    outlines: Option<Arc<super::SavedOutlines>>,
) -> Result<LocalSearchResult, ToolError> {
    cancel.check().map_err(ToolError::cancelled)?;
    if local_search_query::view(query) == local_search_query::View::Relevance {
        return relevance::execute(
            build,
            query,
            paths,
            security,
            cancel,
            response_window,
            (index_store, outlines),
        );
    }
    let (resumed, query) = super::window::resumed(query)?;
    let query = &*query;
    check_each_term(query)?;
    let terms = local_search_query::term_patterns(query);
    let joined = &*local_search_query::normalized(query)?;
    // Every call the row offers restates the terms as the caller wrote them.
    let written = |mut error: ToolError| {
        if let Some(calls) = error.calls.as_deref_mut() {
            local_search_query::as_written(calls, query, joined);
        }
        error
    };
    let mut scan = scan_resumed(
        build,
        joined,
        (paths, security.limits()),
        cancel,
        (response_window, terms),
        resumed,
        index_store.clone(),
        outlines,
    )
    .map_err(written)?;
    if let Some(pause) = scan.paused.take() {
        return super::window::paused_row(build, query, pause, (&scan.query_key, &scan.policy_key));
    }

    let alternates = Alternates::new(query, &scan);
    let mut row =
        page_of(build, joined, (paths, security), cancel, scan, &alternates).map_err(written)?;
    alternates.offer_regex_reading(&mut row);
    alternates.offer_dead_terms(&mut row);
    // Spans that are the caller's one term state only where they are.
    row.derived_value = local_search_query::derived_value(query).map(str::to_owned);
    if let Some(next) = row.next.as_mut() {
        local_search_query::as_written(next, query, joined);
    }
    Ok(row)
}

/// `query`'s scope counted in the engine's count mode from candidate
/// `from` on (in walk order; the ones before are walked, never searched):
/// over the files the walk would read, each matched as a read of it serves
/// it, with no row kept, hashed, ranked, recorded or shaped. `None` when
/// the count failed or missed content.
fn count_scope(
    query: &LocalSearchQuery,
    (paths, limits): (&PathPolicy, octocode_runtime_base::security::SourceLimits),
    cancel: &impl CancellationCheck,
    (index_store, from): (
        Option<Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>>,
        u32,
    ),
) -> Option<octocode_engine::types::TextSearchStats> {
    use octocode_runtime_base::policy::prune::DefaultsFlag;
    let stopped = || cancel.check().is_err();
    let validated = scanned::search_root(query, paths).ok()?;
    let root = validated.canonical;
    let keep = octocode_tools_shared::test_code::Keep::of(local_search_query::test_code(query));
    let verdicts =
        keep.map(|_| Arc::new(octocode_tools_shared::test_code::TestCodeIndex::new(paths)));
    let mut options = scanned::search_options(query, &root);
    options.global_ignore = paths.global_ignore();
    options.index_store = index_store;
    options.test_code = keep
        .zip(verdicts.clone())
        .map(|(keep, index)| octocode_tools_shared::test_code::text_scope(keep, index));
    options.judge = Some(scanned::judge(limits));
    options.row_window = None;
    let mut options = options.probe(octocode_engine::types::SearchOutput::CountMatches);
    // The walk's own order, so `from` names the candidates the page passed.
    options.sort = octocode_engine::types::SearchSort::Traversal;
    let defaults = local_search_query::default_excludes(query).defaults();
    let include = local_search_query::include(query);
    if root.is_dir() {
        options.walk_snapshot = octocode_tools_shared::workspace_walk::current_snapshot(
            &root,
            paths,
            options.ignore,
            defaults,
            include,
        );
    }
    let walk = Arc::new(
        octocode_runtime_base::policy::discovery::WalkAdmission::search(
            paths.clone(),
            root,
            defaults,
            include,
        ),
    );
    let stats = if from == 0 {
        octocode_engine::search::text_search::search_cancellable(options, walk, &stopped)
            .ok()?
            .stats
    } else {
        let stream = octocode_engine::search::text_search::Stream {
            bind: String::new(),
            from,
            pin: None,
            anchor: octocode_engine::search::text_search::Anchor::START,
            enough: Box::new(|_| false),
            prepare: None,
        };
        match octocode_engine::search::text_search::search_stream(options, walk, &stopped, stream)
            .ok()?
        {
            octocode_engine::search::text_search::Streaming::Streamed(streamed) => {
                streamed.result.stats
            }
            octocode_engine::search::text_search::Streaming::Stale => return None,
        }
    };
    let unread = verdicts.is_some_and(|verdicts| !verdicts.unread().is_empty());
    (!stopped() && !unread && !stats.capped.unwrap_or(false) && stats.error_count.unwrap_or(0) == 0)
        .then_some(stats)
}

/// A bad term of a list fails naming that term: the list runs as one joined
/// regex, whose error would name a pattern the caller never wrote.
fn check_each_term(query: &LocalSearchQuery) -> Result<(), ToolError> {
    let terms = &local_search_query::patterns(query).0;
    if terms.len() < 2
        || local_search_query::regex_mode(query) == octocode_contract_types::RegexEngine::Literal
    {
        return Ok(());
    }
    for term in terms {
        super::pattern::check_expression(query, term.as_str())?;
    }
    Ok(())
}

/// The page `query` asks for, cut from `scan` (fresh, or stored and proved
/// unchanged when [`scan_resumed`] took it). Every file the page reads or
/// shows is checked again here, so a file changed since then restarts the
/// snapshot or is denied rather than shown.
pub(super) fn page_of(
    build: &str,
    query: &LocalSearchQuery,
    (paths, security): (&PathPolicy, &ContentSecurity),
    cancel: &impl CancellationCheck,
    mut scan: Scanned,
    alternates: &Alternates<'_>,
) -> Result<LocalSearchResult, ToolError> {
    // The bytes a stored scan's secret check must read, or `None` when the
    // scan is fresh; a stored file whose digest is missing reads as changed.
    let digests = scan.digests.take();
    let expected_digest = |source: &std::path::Path| match &digests {
        Some(digests) => super::sources::Expected::Stored(digests.get(source).copied()),
        None => super::sources::Expected::Fresh,
    };
    let root = &scan.validated.canonical;
    refuse_binary_target(root, &scan.validated.display, &scan.parsed.stats)?;
    let output_root = if root.is_file() {
        root.parent().unwrap_or(root)
    } else {
        root.as_path()
    };
    let saved = scan.outlines.take();
    let scope = PageScope {
        query,
        paths,
        output_root,
        expected_digest: &expected_digest,
        security,
        cancel,
        judged: &scan.learned.judged,
        outlines: saved.as_deref(),
    };
    let shaped = match scan.seek.take() {
        Some(packed) => shape_stored_page(&scope, &packed, scan.page_budget, &scan.learned)?,
        None => shape_page(
            &scope,
            &mut scan.parsed,
            scan.page_budget,
            (
                scan.stored_redaction.as_deref(),
                scan.reusable.is_some() && scan.stream.is_none(),
                scan.stream.as_ref(),
            ),
            &scan.learned,
        )?,
    };
    let mut view = shaped.view;
    let reusable = scan
        .reusable
        .take()
        .zip(shaped.packed)
        .map(|(walked, value)| super::manifest::Fresh {
            value,
            query_key: std::mem::take(&mut scan.query_key),
            redaction: shaped.redaction,
            skipped: Arc::clone(&scan.skipped),
            walked,
            learned: Arc::clone(&scan.learned),
        });
    let next = if scan.stream.is_some() {
        // A streamed page continues the walk, not a stored scan.
        super::cursor::walk_next(
            build,
            query,
            shaped.walk.as_ref(),
            view.layout.offset + view.layout.length,
        )?
    } else {
        cursor(
            query,
            &view,
            &scan.identity,
            reusable,
            std::mem::take(&mut scan.policy_key),
            &|| cancel.check().is_err(),
        )?
    };
    cancel.check().map_err(ToolError::cancelled)?;
    let rows = annotate_rows(
        &scope,
        &view.layout,
        (std::mem::take(&mut view.parsed.files), &view.facts),
        &shaped.redacted,
        shaped.outlines,
    );
    let page = Page {
        root,
        layout: &view.layout,
        scanned: &view.parsed.stats,
        skipped: &scan.skipped,
        alternates,
        total_files: view.totals.files,
    };
    let continuation_missing = next.is_none();
    let mut result = settle_row(&scope, &page, rows, next, continuation_missing)?;
    for file in &mut result.files {
        let absolute = output_root.join(&file.path);
        // A row of a source whose shown rows the page's check all cut from
        // one judgment of it shows cuts of that judgment, with the line
        // numbers and joins of its window: judged, for the gate. A source
        // with a row no judgment cut (one withheld, or judged alone) is
        // noted by none, and the gate judges each of its rows.
        if security.judged_whole(&absolute) {
            for row in file.matches.iter().flatten() {
                security.show(&absolute, &row.value);
            }
        }
        file.path = paths
            .workspace_relative(&absolute)
            .unwrap_or_else(|| absolute.to_string_lossy().into_owned());
    }
    super::leads::add_window_reads(&mut result);
    result.warnings.extend(shaped.notes);
    result.source_snapshot = Some(scan.identity);
    Ok(result)
}

/// A search whose whole target is one file the scan skipped as binary from
/// its leading bytes searched nothing: an empty row there would read as
/// absence, so it is refused as astSearch and localFetch refuse it. A file
/// cut at a later NUL (`binaryQuit`) was searched up to it and stays a row.
fn refuse_binary_target(
    root: &std::path::Path,
    shown: &str,
    scanned: &octocode_engine::types::TextSearchStats,
) -> Result<(), ToolError> {
    if root.is_file() && scanned.skipped_binary_count.unwrap_or(0) > 0 {
        return Err(ToolError::policy(
            octocode_runtime_base::policy::PolicyError::new(
                octocode_runtime_base::policy::PolicyErrorCode::BinaryContent,
                format!(
                    "{shown} is binary content (a NUL in its leading bytes), not text; it was not searched."
                ),
            ),
        ));
    }
    Ok(())
}

/// A cut page whose shown values are verified.
pub(super) struct Shaped {
    pub(super) packed: Option<super::packed::Encoded>,
    /// The page cut, as its own small scan.
    pub(super) view: PageView,
    pub(super) redacted: Redacted,
    /// What redacting the scan changed, for a stored scan's later pages.
    pub(super) redaction: Redaction,
    /// Outlines parsed from the verified reads (see [`verify_shown`]).
    pub(super) outlines: Outlines,
    /// Scan-wide facts the row states (a `keyPath` scope's shared lines).
    pub(super) notes: Vec<String>,
    /// Where a streamed page's walk goes on; `None` when it ended.
    pub(super) walk: Option<WalkCut>,
}

/// Redact the scan, order it, cut the page, and verify what it shows.
/// A fresh scan (`fresh`) is encoded for its cursor: by file once its page
/// is cut, or whole when its page judges rows before cutting
/// (classification) or shows none (a list view); see [`super::packed`].
/// A ranked scan's page starts at the query's row offset (`scanOffset`);
/// a streamed page where its walk stands.
///
/// Every file the page reads or shows passes the read policy first: the
/// key-block reads inside [`redact_scan`] and each shown file here. A file
/// the page neither reads nor shows is checked on the page that shows it,
/// so a path swapped for a symlink after the walk never has its bytes read
/// or its rows shown.
pub(super) fn shape_page(
    scope: &PageScope<'_, impl CancellationCheck>,
    parsed: &mut octocode_engine::types::TextSearchResult,
    page_budget: usize,
    (stored_redaction, fresh, stream): (
        Option<&Redaction>,
        bool,
        Option<&scanned::streamed::StreamFacts>,
    ),
    learned: &super::manifest::Learned,
) -> Result<Shaped, ToolError> {
    let PageScope {
        query,
        paths,
        output_root,
        ..
    } = *scope;
    let cancelled = || scope.cancel.check().is_err();
    let (mut redacted, withheld, redaction) = redact_scan(scope, parsed, stored_redaction)?;
    let offset = page_offset(query);
    // What a keyPath scope cannot separate is said once, on the first page.
    let notes = local_search_query::key_path(query)
        .filter(|_| offset == 0 && stream.is_none_or(|facts| facts.listed == 0))
        .and_then(|key_path| {
            super::key_scope::shared_note(key_path, (paths, output_root), &parsed.files)
        })
        .into_iter()
        .collect::<Vec<_>>();
    let whole = super::layout::list_view(local_search_query::view(query));
    // A whole scan is encoded before the page reorders and fills it;
    // deflated only if the page's cursor keeps it (see
    // `manifest::put_checked`).
    let mut packed = (fresh && whole && !parsed.files.is_empty())
        .then(|| super::manifest::encode_checked(parsed, &cancelled))
        .flatten();
    // The files with a key-block scan, by path: the page that shows one
    // reads it again.
    let key_scans = if fresh && !whole && !redaction.key_files.is_empty() {
        redaction
            .key_files
            .iter()
            .map(|key| key.path.clone())
            .collect::<std::collections::HashSet<_>>()
    } else {
        std::collections::HashSet::new()
    };
    order_files(query, &mut parsed.files);
    let total_rows: usize = parsed.files.iter().map(|file| file.matches.len()).sum();
    let total_files = parsed.files.len();
    // The files the page is cut from: a stream's own; a ranked scan's from
    // the file holding the page's offset on (`before` keeps the rest, for
    // the scan's encoding).
    let (mut window, before, walking) = match stream {
        Some(facts) => (
            std::mem::take(&mut parsed.files),
            Vec::new(),
            Walking {
                start_row: facts.start_row,
                ended: facts.ended,
                totals: Vec::new(),
            },
        ),
        None if whole => (
            std::mem::take(&mut parsed.files),
            Vec::new(),
            Walking {
                start_row: offset,
                ended: true,
                totals: Vec::new(),
            },
        ),
        None => {
            let (first, start_row) = file_at(&parsed.files, offset);
            let window = parsed.files.split_off(first);
            (
                window,
                std::mem::take(&mut parsed.files),
                Walking {
                    start_row,
                    ended: true,
                    totals: Vec::new(),
                },
            )
        }
    };
    let mut window = TextSearchResult {
        files: std::mem::take(&mut window),
        stats: parsed.stats.clone(),
    };
    let (mut layout, outlines) = cut_window(scope, &mut window, page_budget, &walking, learned)?;
    // Where the walk goes on after this page, from the cut as made.
    let mut walk = stream.and_then(|facts| {
        let cut = walk_cut(facts, &window.files, &layout.shown, layout.list);
        layout.walked(facts.listed, cut.is_some(), facts.carried);
        cut
    });
    if stream.is_none() {
        layout.placed(offset, if whole { total_files } else { total_rows });
    }
    // A listed page reads no file, so `verify_shown` skips the policy check
    // that every other page makes there for each shown file.
    if layout.list {
        for (index, _) in &layout.shown {
            validate_matched(paths, &output_root.join(&window.files[*index].path))?;
        }
    }
    // Only encode or keep `packed` when `cursor` will actually store the scan
    // (multi-page result or an explicit snapshot request).
    let keeps_scan = total_files > 0
        && stream.is_none()
        && (local_search_query::snapshot(query).is_some() || layout.more);
    if !keeps_scan {
        packed = None;
    } else if fresh && !whole {
        // A seekable scan is encoded once its page is cut and before the
        // page verifies its own rows: a stored page holds values as the scan
        // had them, never as one page materialized them.
        let price = super::layout::row_price(query, paths, output_root);
        packed = super::page_view::encode_files(
            &before.iter().chain(&window.files).collect::<Vec<_>>(),
            &window.stats,
            (&price, page_budget),
            (&redacted, &key_scans),
            (octocode_engine::memory::MEMORY.limit(), &cancelled),
        );
    }
    drop(before);
    let ((view, outlines), redacted) = verify_window(
        scope,
        (window, &[]),
        layout,
        (total_files, &mut redacted, &withheld),
        outlines,
    )?;
    // The cursor carries what the walk counted up to its cut, as verified.
    if let (Some(walk), Some(facts)) = (walk.as_mut(), stream) {
        walk.count(facts.carried.counted, &view.parsed.stats);
    }
    Ok(Shaped {
        packed,
        view,
        redacted,
        redaction,
        outlines,
        notes,
        walk,
    })
}

/// The row offset a ranked scan's page starts at: rows (files on a list
/// page) the pages before listed.
fn page_offset(query: &LocalSearchQuery) -> usize {
    local_search_query::scan_offset(query).map_or(0, |offset| offset as usize)
}

/// The file of `files` holding row `offset` (counted over every file's
/// rows), and that row's place in it; past the last row, the last file and
/// its end.
fn file_at(files: &[octocode_engine::types::TextSearchFile], offset: usize) -> (usize, usize) {
    let mut before = 0usize;
    for (index, file) in files.iter().enumerate() {
        let rows = file.matches.len();
        if offset < before + rows || index + 1 == files.len() {
            return (index, offset - before);
        }
        before += rows;
    }
    (0, 0)
}

/// Cut the page from `window` at `page_budget`, its names priced from the
/// outlines the cut reads (kept for the page's shown files) and the prices
/// earlier pages of the scan `learned`. A file the window holds only some
/// rows of (`walking.totals`) is priced for those rows alone, so its price
/// is not learned.
fn cut_window(
    scope: &PageScope<'_, impl CancellationCheck>,
    window: &mut TextSearchResult,
    page_budget: usize,
    walking: &Walking,
    learned: &super::manifest::Learned,
) -> Result<(Layout, CutOutlines), ToolError> {
    let mut cut = CutOutlines::default();
    let mut outline = |files: &[(usize, &octocode_engine::types::TextSearchFile)]| {
        outline_for_cut(scope, files, &mut cut)
    };
    let mut pricing = NamePricing::new(learned.prices.by_index(&window.files), &mut outline);
    let layout = Layout::cut(
        scope.query,
        scope.paths,
        scope.output_root,
        window,
        page_budget,
        (&mut pricing, walking),
    )?;
    let mut priced = pricing.priced;
    priced.retain(|index, _| {
        walking.totals.get(*index).is_none_or(|total| {
            window
                .files
                .get(*index)
                .is_some_and(|file| file.matches.len() == *total)
        })
    });
    learned.prices.learn(&window.files, priced);
    Ok((layout, cut))
}

/// The page `layout` cut from `window` as its view, every shown value
/// verified; `total_files` is the scan's, `ranks` where each window file's
/// rows sit in their file when the window holds only some of them.
fn verify_window(
    scope: &PageScope<'_, impl CancellationCheck>,
    (window, ranks): (TextSearchResult, &[(u32, u32)]),
    layout: Layout,
    (total_files, redacted, withheld): (usize, &mut Redacted, &super::verify::Withheld),
    mut cut: CutOutlines,
) -> Result<((PageView, Outlines), Redacted), ToolError> {
    let (mut view, indexes) = PageView::dense(window, layout);
    view.totals.files = octocode_engine::num::saturating_u32(total_files);
    view.ranked_in_files(&indexes, ranks);
    // The cut's outlines, by the page file each was parsed for.
    let mut cut = indexes
        .iter()
        .enumerate()
        .filter_map(|(page, index)| Some((page, cut.remove(index)?)))
        .collect::<CutOutlines>();
    let mut outlines = Outlines::new();
    verify_shown(
        scope,
        &mut view.parsed,
        &view.layout,
        (redacted, withheld),
        (&mut cut, &mut outlines),
    )?;
    Ok(((view, outlines), std::mem::take(redacted)))
}

/// The page of a seekable stored scan at the query's row offset, cut from
/// the files its frames hold from there on: no row is redacted, ordered or
/// ranked again (its first page did that once for every page), and the
/// page is cut at this call's budget, its names priced as a first page
/// prices its own. Its files' key-block scans are checked against their
/// stored bytes, and its shown values verified, as on any page.
fn shape_stored_page(
    scope: &PageScope<'_, impl CancellationCheck>,
    packed: &super::packed::Packed,
    page_budget: usize,
    learned: &super::manifest::Learned,
) -> Result<Shaped, ToolError> {
    let PageScope { query, cancel, .. } = *scope;
    let offset = page_offset(query);
    let mut holds = super::layout::page_holds(query, scope.paths, scope.output_root, page_budget);
    let Some(StoredWindow {
        parsed: mut window,
        start_row,
        ended,
        mut redacted,
        key_scans,
        ranks,
        total_files,
        total_rows,
    }) = PageView::stored_window(
        packed,
        (
            offset,
            local_search_query::view(query) == local_search_query::View::Content
                && !local_search_query::context(query).is_empty(),
        ),
        &mut holds,
        &|| cancel.check().is_err(),
    )
    else {
        cancel.check().map_err(ToolError::cancelled)?;
        return Err(super::cursor::changed_since_scan(query));
    };
    check_key_scans(scope, &window.files, &key_scans)?;
    let walking = Walking {
        start_row,
        ended,
        totals: ranks.iter().map(|(_, total)| *total as usize).collect(),
    };
    let (mut layout, outlines) = cut_window(scope, &mut window, page_budget, &walking, learned)?;
    layout.placed(offset, total_rows);
    let ((view, outlines), redacted) = verify_window(
        scope,
        (window, &ranks),
        layout,
        (
            total_files as usize,
            &mut redacted,
            &super::verify::Withheld::new(),
        ),
        outlines,
    )?;
    Ok(Shaped {
        packed: None,
        view,
        redacted,
        redaction: Redaction::default(),
        outlines,
        notes: Vec::new(),
        walk: None,
    })
}
