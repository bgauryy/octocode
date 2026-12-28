use exact_miss::exact_miss;
use gaps::ScopeGaps;
use groups::group_files;
use memo::{SCANS, fresh_scan, remember_scan, scan_key, stored_scan};
use octocode_engine::num::saturating_u32;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::{execution::cancel::CancellationCheck, policy::path::PathPolicy};
use octocode_syntax::structural::{StructuralDemand, StructuralDetailedMatch};
use qualified::qualified_miss;
use query::OwnedMatch;
use render::render_match_page;
use rows::{MatchRow, diag, match_value};
use scan::sort_files;
use scope::{Inapplicable, compile_in_grammars, infer_grammar, resolve_scope};
use serde_json::Value;
use snapshot::{interrupted_rescan, match_snapshot_under};

/// Chars a page's files may take: the response window less the row around
/// them ([`super::rows_budget`]); page 1's census and the diagnostics are
/// measured where a page is cut.
fn content_budget(response_window: Option<usize>, q: MatchQuery<'_>, paths: &PathPolicy) -> usize {
    super::rows_budget(response_window, (&q.to_value(), paths), 0, q.provenance())
}

/// [`content_budget`] of a canonical match `row` under `window` in the
/// workspace `root`, opened as a call opens it.
#[cfg(test)]
pub(super) fn content_budget_of(root: &std::path::Path, window: usize, row: &Value) -> usize {
    let row = octocode_runtime_base::test_support::opened(ToolId::StructureSearch, row);
    let query: octocode_contract_types::StructureSearchQueryMatch =
        serde_json::from_value(row).expect("canonical match row");
    let (paths, _) = octocode_runtime_base::test_support::simple_policy(root);
    content_budget(Some(window), MatchQuery::Content(&query), &paths)
}

/// The views that list files, not matches.
fn file_list(q: MatchQuery<'_>) -> bool {
    matches!(q.result_view().as_deref(), Some("paths" | "countMatches"))
}

/// The size a match's row adds to its page.
fn row_chars(row: &MatchRow) -> usize {
    stated_chars(row.value.clone())
}

/// The size of a match row `value` as the response states it: without the
/// positions the response drops ([`super::placed_rows::drop_placing_positions`]:
/// a lean row's start column and clip mark, each capture's column) and the
/// values the hoist stage omits
/// ([`octocode_runtime_base::response::hoist::apply_at`]), as the hit string
/// the response turns it into
/// ([`octocode_runtime_base::response::symbol_outline::hit_text`]). What
/// depends on the page is priced where a page lists the row
/// ([`stream::cut_content`]): the start column a row on a shared or long line
/// keeps ([`groups::column_chars`]), the declaration it names and its
/// `enclosing` tag as a string states it ([`enclosing::NAMED_ROW_CHARS`]); a
/// row that stays an object is charged the difference to its `enclosing`
/// field.
fn stated_chars(mut value: Value) -> usize {
    if let Some(row) = value.as_object_mut() {
        row.remove(rows::WINDOWED);
        if rows::is_lean(row) {
            row.remove("column");
            row.remove("clipped");
        }
        super::placed_rows::drop_capture_columns(row);
    }
    octocode_runtime_base::response::hoist::apply_at(
        ToolId::StructureSearch,
        "/data/files/*/matches/*",
        &mut value,
    );
    let size = |value: &Value| octocode_engine::json_size::utf16_units(value).unwrap_or(0) + 1;
    match octocode_runtime_base::response::symbol_outline::hit_text(&value) {
        Some(text) => size(&Value::String(text)),
        None => size(&value) + enclosing::OBJECT_TAG_EXTRA_CHARS,
    }
}

/// A match's row under `q`'s row shape.
fn match_row(
    q: MatchQuery<'_>,
    m: &StructuralDetailedMatch,
    cancel: &dyn CancellationCheck,
) -> Result<MatchRow, ToolError> {
    match_value(
        m,
        q.capture_text().unwrap_or(false),
        (q.provenance(), q.content().is_none()),
        cancel,
    )
}

/// The row price of a match under `q`'s row shape.
fn match_price(
    q: MatchQuery<'_>,
    m: &StructuralDetailedMatch,
    cancel: &dyn CancellationCheck,
) -> Result<u32, ToolError> {
    Ok(saturating_u32(stated_chars(match_row(q, m, cancel)?.value)))
}

/// What a directory scan keeps of each match: a file view needs only the
/// counts; a match view prices every row (a window's pages are cut from the
/// prices) and rebuilds only the rows of the page it shows, and with
/// `pages` (its page starts, the names of its matches and whether it resumes inside the file the
/// window before ended in) ends at a start of its pages
/// ([`scan::Keeps::Page`]).
fn demand<'a>(
    q: MatchQuery<'_>,
    price: &'a (dyn Fn(&StructuralDetailedMatch) -> u32 + Sync),
    pages: Option<(
        &'a octocode_syntax::structural::PageStarts<'a>,
        &'a octocode_syntax::structural::MatchNames<'a>,
        bool,
    )>,
) -> StructuralDemand<'a> {
    match pages {
        _ if file_list(q) => StructuralDemand::Count,
        Some((page_starts, names, resumes_inside)) => {
            StructuralDemand::Paged(octocode_syntax::structural::PagedWindow {
                price,
                names,
                page_starts,
                resumes_inside,
            })
        }
        None => StructuralDemand::Priced(price),
    }
}

pub fn execute_match(
    build: &'static str,
    q: MatchQuery<'_>,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    response_window: Option<usize>,
) -> Result<Value, ToolError> {
    execute_match_with_index(build, q, paths, cancel, response_window, None)
}

pub(super) fn execute_match_with_index(
    build: &'static str,
    q: MatchQuery<'_>,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Value, ToolError> {
    run_match_under_with_index(build, q, paths, cancel, response_window, index_store)
        .map(stated_match)
        .map(octocode_runtime_base::response::result::finished)
}

/// A match row states its operation, as a symbols or syntaxTree row does:
/// a page read through a cursor, which names no request, says what it is
/// by it (the fresh page drops it, an echo of its query). A failed row
/// (a restart) states its error alone.
fn stated_match(mut out: Value) -> Value {
    if out.get("status").and_then(Value::as_str) != Some("error")
        && let Some(row) = out.as_object_mut()
    {
        row.shift_insert(0, "operation".to_owned(), Value::from("match"));
    }
    out
}

/// A window past the first whose candidates before it are not the ones the
/// windows before it evaluated: its `scanOffset` counts other files, or the
/// file the window before ended inside is not the one it reads first.
fn window_moved(build: &str, q: MatchQuery<'_>, scan: &types::Scan) -> bool {
    q.snapshot().is_some_and(|pin| {
        let (bare, start) = snapshot::uncounted(&pin);
        let listed = scan.listed_before.as_deref().map(|listed| {
            if start.carry > 0 {
                snapshot::built(listed, build)
            } else {
                listed.to_owned()
            }
        });
        q.scan_offset() > 0
            && (listed.as_deref() != Some(bare) || (start.carry > 0 && !scan.resumed_inside))
    })
}

/// What a fresh scan of a row's window answers.
enum Fresh {
    /// The answer itself: a moved window's restart, or a ranked window the
    /// time budget paused ([`standing`]).
    Answered(Value),
    /// The scan, sorted, and when it started; with a ranked scan's last
    /// window, the query its pages answer as (its first window's).
    Scanned(
        Option<Box<OwnedMatch>>,
        Box<types::Scan>,
        std::time::SystemTime,
    ),
}

/// A fresh scan of `q`'s window: a ranked order's windows add up to the whole
/// scope before any file is listed, and its later pages scan the whole scope.
fn fresh_window(
    (build, q): (&str, MatchQuery<'_>),
    scope: &types::Scope,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    (continues, budget): (bool, usize),
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Fresh, ToolError> {
    let ranked = !scope.is_file && standing::ranks_whole_scope(q);
    let (mut scan, mut started) = if continues && ranked {
        standing::rescan(q, scope, paths, cancel, index_store)?
    } else {
        fresh_scan(q, scope, paths, cancel, budget, index_store)?
    };
    let moved = || {
        Fresh::Answered(octocode_runtime_base::response::result::stale_snapshot(
            octocode_runtime_base::response::result::restart_query(
                ToolId::StructureSearch,
                &q.to_value(),
            ),
        ))
    };
    if !continues && window_moved(build, q, &scan) {
        return Ok(moved());
    }
    let mut from_start = None;
    if !continues && ranked {
        match standing::advance(q, scope, paths, cancel, (scan, started), index_store)? {
            standing::Ranked::Paused(page) => return Ok(Fresh::Answered(page)),
            standing::Ranked::Moved => return Ok(moved()),
            standing::Ranked::Whole(whole, first_started) => {
                (scan, started) = (*whole, first_started);
                from_start = Some(Box::new(q.at_scan_start()));
            }
        }
    }
    sort_files(
        from_start.as_deref().map_or(q, OwnedMatch::query),
        &mut scan.files,
    );
    Ok(Fresh::Scanned(from_start, Box::new(scan), started))
}

#[cfg(test)]
fn run_match_under(
    build: &str,
    q: MatchQuery<'_>,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    response_window: Option<usize>,
) -> Result<Value, ToolError> {
    run_match_under_with_index(build, q, paths, cancel, response_window, None)
}

/// [`execute_match`] as the build `build` would answer: the build is an input
/// of every snapshot, so a page minted by another build is refused.
fn run_match_under_with_index(
    build: &str,
    q: MatchQuery<'_>,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Value, ToolError> {
    cancel.check().map_err(ToolError::cancelled)?;
    let scope = resolve_scope(q, paths, cancel)?;
    if scope.is_file && !scope.only.keeps(&scope.canonical) {
        return Ok(scope.only.excluded_file(&q.to_value()));
    }
    let continues = q.continues();
    let budget = content_budget(response_window, q, paths);
    let key = scan_key(q, paths);
    // A continuation page reuses the scan its first page stored when nothing
    // it read changed; the snapshot below still decides whether it serves.
    let stored = q
        .snapshot()
        .filter(|_| continues)
        .and_then(|snapshot| stored_scan(&snapshot, &key, &scope));
    let fresh = stored.is_none();
    // The query a ranked scan's last window answers as: its first window's.
    let from_start;
    let (q, scan, started) = match stored {
        Some(scan) => (q, scan, octocode_engine::stamp::settle_clock()),
        None => match fresh_window(
            (build, q),
            &scope,
            paths,
            cancel,
            (continues, budget),
            index_store,
        )? {
            Fresh::Answered(out) => return Ok(out),
            Fresh::Scanned(whole, scan, started) => {
                from_start = whole;
                let q = from_start.as_deref().map_or(q, OwnedMatch::query);
                (q, std::sync::Arc::from(scan), started)
            }
        },
    };
    let mut scope = scope;
    let grammars = compile_in_grammars(q, &scope, &scan);
    scope.inferred = infer_grammar(q, &scope, &scan, &grammars)?;
    // The parsers the walk read files with, in a grammar the query compiles in.
    scope.compiled = scan
        .census
        .keys()
        .filter(|extension| {
            grammars
                .iter()
                .any(|grammar| grammar.outcome.is_ok() && grammar.extensions.contains(*extension))
        })
        .cloned()
        .collect();
    let inapplicable = Inapplicable::of(q, &scan);
    // A later window's pages carry the rows before it, so they count on
    // from there.
    let before = snapshot::listed_before(q);
    // A window that ends before its scope binds its end to its pages, so a
    // later page rescans the same files under any budget.
    let snapshot = snapshot::ended(
        snapshot::counted(match_snapshot_under(build, q, &scope, &scan), before),
        scan.scan_resume
            .filter(|_| scan.truncated)
            .map(|resume| snapshot::WindowEnd {
                resume,
                split: scan.page_split,
                filled: scan.filled,
            }),
    );
    // A page number without a snapshot asks for that page of a fresh scan;
    // only a snapshot that no longer matches is stale.
    if continues && q.snapshot().is_some_and(|given| given != snapshot) {
        if !fresh {
            // A stored scan is only a candidate: a page whose query no longer
            // matches it is answered by a fresh scan, exactly as without one.
            if let Some(stale) = q.snapshot() {
                SCANS.evict(&stale);
            }
            return run_match_under_with_index(
                build,
                q,
                paths,
                cancel,
                response_window,
                index_store,
            )
            .map(octocode_runtime_base::response::result::finished);
        }
        if let Some(error) = interrupted_rescan(q, &scan) {
            return Err(error);
        }
        return Ok(octocode_runtime_base::response::result::stale_snapshot(
            octocode_runtime_base::response::result::restart_query(
                ToolId::StructureSearch,
                &q.to_value(),
            ),
        ));
    }
    let row_paths = super::RowPaths::new(paths, &scope.canonical, scope.is_file);
    let mut grouped = group_files(q, &scan.files, row_paths, cancel)?;
    grouped.skipped_grammars = inapplicable.counts();
    grouped.uncompiled = inapplicable.kinds_notice(q);
    // Group paths are rooted at the scope's parent; the notice names them as
    // the response names rows, each at its first syntax error, and page 1
    // leads to the first one's syntax tree there.
    let error_lead = std::cell::RefCell::new(None);
    grouped.recovered = grouped.recovered.respelled(|shown| {
        let file = row_paths.file(shown);
        let delivered = row_paths.delivered(shown);
        match types::first_error_line(&scope, &file) {
            Some(line) => {
                error_lead.borrow_mut().get_or_insert((file, line));
                format!("{delivered}:{line}")
            }
            None => delivered,
        }
    });
    let error_lead = error_lead.into_inner();
    grouped.recovered_bodies = grouped
        .recovered_bodies
        .respelled(|shown| row_paths.delivered(shown));
    let bounds = window_bounds(before, &scan);
    // The diagnostics a page states, every file that raised one named, are
    // measured, not reserved: a published page holds that much less.
    let budget = budget
        .saturating_sub(render::diagnostics_chars(q, &scope, &scan, &grouped))
        .max(1);
    let mut census = render::Census::of(q, (&scope, row_paths.policy()), &scan, &grouped)?;
    let rows = page_rows::PageRows {
        snapshot: &snapshot,
        key: &key,
        proved: !fresh,
    };
    let page = if file_list(q) {
        Ok(census.page(q, &scan, &grouped, (budget, before, row_paths)))
    } else {
        let census = census.content_chars(q, &scan, &grouped, (budget, before));
        content_page(
            q,
            (&scope, &scan),
            &mut grouped,
            (budget, census, before, bounds),
            (row_paths, rows),
            cancel,
        )
    };
    let page = match page {
        Ok(page) => page,
        Err(groups::RebuildError::Evidence(error)) => return Err(error),
        Err(groups::RebuildError::SourceChanged) => {
            // A file on this page changed after the scan priced it.
            if !fresh {
                if let Some(stale) = q.snapshot() {
                    SCANS.evict(&stale);
                }
                return run_match_under_with_index(
                    build,
                    q,
                    paths,
                    cancel,
                    response_window,
                    index_store,
                )
                .map(octocode_runtime_base::response::result::finished);
            }
            return Ok(octocode_runtime_base::response::result::stale_snapshot(
                octocode_runtime_base::response::result::restart_query(
                    ToolId::StructureSearch,
                    &q.to_value(),
                ),
            ));
        }
    };
    // An installed grammar may accept a pattern as plain text even when
    // no file in this directory uses it. If the first window rejected all
    // its parsers, check the remaining grammar choices before rejecting:
    // a later file may still supply a compatible parser.
    if q.scan_offset() == 0
        && let Some(error) = inapplicable.rejection()
        && (!scan.truncated
            || (scope.language.is_none()
                && matches!(
                    gaps::directory_choice(
                        q,
                        &scope.canonical,
                        &scope.parsers,
                        &scan,
                        paths,
                        cancel
                    )?,
                    octocode_tools_shared::ast_rule::GrammarChoice::Invalid
                )))
    {
        let compiles = |rule: &serde_json::Value| {
            scan.census.keys().any(|extension| {
                let parser = std::collections::BTreeSet::from([extension.clone()]);
                octocode_tools_shared::ast_rule::compile_check(&parser, None, Some(rule)).is_ok()
            })
        };
        return Err(continuations::body_lead(
            ToolError::new(error.code, error.message.clone()),
            q,
            &compiles,
        ));
    }
    // A window with no rows and no continuation states absence, so it names the
    // skipped walks though the scan's first page already did.
    let states_absence = grouped.groups.is_empty() && !scan.truncated;
    // Only an empty scan offers what lies beyond it: a page with matches
    // already answers, and its skipped paths stay counted in `skippedPaths`.
    let gaps = if scope.is_file || grouped.total_matches > 0 {
        ScopeGaps::default()
    } else {
        let other_language = grouped.parsed_files == 0 && q.language().is_some();
        ScopeGaps::of(
            q,
            (&scope, &scan),
            paths,
            (states_absence, other_language),
            cancel,
        )
    };
    let qualified = qualified_miss(q, &scope, &scan, (paths, row_paths), cancel);
    let exact_miss_scope = grouped.total_matches == 0
        // A filtered match proves the pattern did run against this construct.
        && scan.test_code_excluded.lines == 0
        && grouped.scanned_files > 0
        && !scan.truncated
        && q.scan_offset() == 0;
    let mut out = render_match_page(
        (build, q),
        &scope,
        &scan,
        grouped,
        &snapshot,
        gaps,
        (&page, census, row_paths, bounds),
        cancel,
    )?;
    // A page with matches keeps no hints (they recover an empty or failed
    // row), so there the note is a warning: its matches look complete but
    // the fuller form's are missing.
    if let Some(note) = exact_miss::fuller_form_hint(q, &scope) {
        if out["status"] == "empty" {
            octocode_runtime_base::response::result::add_hints(&mut out, [note]);
        } else {
            octocode_runtime_base::response::paging::push_warnings(&mut out, [note]);
        }
    }
    if exact_miss_scope {
        explain_miss(q, (&scope, &*scan), paths, cancel, &mut out);
    }
    if let Some(qualified) = qualified {
        qualified.attach(&mut out);
    }
    if !q.continues()
        && let Some(lead) = error_lead.and_then(|(file, line)| {
            continuations::tree_lead(q, &scope, &file, Some(u64::from(line)))
        })
    {
        // Where the row's matches may be missing: a lead it needs, beside
        // its evidence.
        out["calls"]["syntaxError"] = octocode_runtime_base::response::result::required_call(lead);
    }
    // Inline source is rescanned by each page: nothing on disk names it.
    if fresh
        && scope.inline.is_none()
        && out["calls"]
            .as_object()
            .is_some_and(|next| next.contains_key("nextPage"))
    {
        remember_scan((snapshot, key), &scope, &scan, paths, started);
    }
    Ok(out)
}

/// Where `scan`'s window's stream lies in its files' matches: past the
/// matches the window before listed of the file it ended inside, when this
/// window read that file again (its first), and up to the page start inside
/// its own last file it ended at.
fn window_bounds(start: snapshot::WindowStart, scan: &types::Scan) -> stream::Bounds {
    stream::Bounds {
        carry: if scan.resumed_inside {
            octocode_engine::num::saturating_usize(start.carry)
        } else {
            0
        },
        split: scan
            .page_split
            .map(|split| octocode_engine::num::saturating_usize(u64::from(split))),
    }
}

/// The content page from `q`'s row offset (the walk's; this window's
/// stream, `bounds` of its files' matches, starts after the `before` rows
/// the windows before it listed): the files it can reach are built (rows
/// and outlines, [`groups::build_files`]), then cut exactly as published
/// ([`stream::cut_content`]), with `census` characters charged to a
/// window's first page, and shown. It never passes the window's end; the
/// next page reads on in the window, else in the next window. A shown file
/// whose match did not finish this time is counted and disclosed as the scan
/// counts a file its limit cut.
fn content_page(
    q: MatchQuery<'_>,
    (scope, scan): (&types::Scope, &types::Scan),
    grouped: &mut types::Grouped,
    (budget, census, before, bounds): (usize, usize, snapshot::WindowStart, stream::Bounds),
    (row_paths, rows): (super::RowPaths<'_>, page_rows::PageRows<'_>),
    cancel: &dyn CancellationCheck,
) -> Result<stream::StreamPage, groups::RebuildError> {
    let spans = bounds.spans(&grouped.groups);
    let total = spans.iter().map(ExactSizeIterator::len).sum::<usize>();
    let local = q.row_offset().saturating_sub(before.before);
    let offset = before.before.saturating_add(local);
    let walked = before.before.saturating_add(total as u64);
    // The walk's page 1 holds at least the room its scan cut it with for
    // the census ([`stream::census_reserve`]): it ends where the scan's
    // page 1 did, so the window's later pages are the scan's, each full.
    let census = match (q.continues(), q.scan_offset()) {
        (true, _) => 0,
        (false, 0) => census.max(stream::census_reserve(budget)),
        (false, _) => census,
    };
    let limit = stream::page_limit(q);
    let Some(start) = usize::try_from(local)
        .ok()
        .and_then(|local| stream::locate(&spans, local))
    else {
        let end = grouped.groups.len();
        return Ok(stream::StreamPage {
            window: end..end,
            pages: 0,
            more: false,
            oversized: false,
            pagination: stream::content_pagination(offset, 0, walked),
            next_row: None,
        });
    };
    let budget = budget.max(1);
    let reach = stream::reach(&grouped.groups, &spans, start, limit, (budget, census));
    let built = groups::build_files(
        q,
        scope,
        &scan.files,
        &mut grouped.groups[reach.clone()],
        row_paths,
        Some(rows),
        cancel,
    )?;
    let (slices, oversized) = stream::cut_content(
        &grouped.groups[reach.clone()],
        &spans[reach.clone()],
        &built,
        start.1,
        limit,
        (budget, census),
    );
    let window = reach.start..reach.start + slices.len();
    let mut unfinished = Vec::new();
    for ((group, file), slice) in grouped.groups[window.clone()]
        .iter_mut()
        .zip(built)
        .zip(&slices)
    {
        match file.rows {
            Ok(rows) => groups::show(group, &rows, slice.clone(), &file.view),
            // Shown with its path alone, as the scan shows a file its limit
            // cut; its sizes stay, so the page cut does not move.
            Err(diagnostics) => unfinished.push(diagnostics),
        }
    }
    grouped.unevaluated_files = grouped
        .unevaluated_files
        .saturating_add(saturating_u32(unfinished.len()));
    grouped
        .diagnostics
        .extend(unfinished.iter().flatten().map(diag));
    let length = slices.iter().map(ExactSizeIterator::len).sum::<usize>() as u64;
    let more = offset.saturating_add(length) < walked;
    Ok(stream::StreamPage {
        window,
        pages: 0,
        more,
        oversized,
        pagination: stream::content_pagination(offset, length, walked),
        next_row: more.then(|| offset.saturating_add(length)),
    })
}

/// What an empty whole scan can say of its rule: the literal tokens of its
/// patterns that look like metavariables (a note beside the rest, never in
/// place of it), then the first that applies of: its relation read only a
/// neighbor, its text is another kind's, or its pattern differs from the
/// declarations the scope holds.
fn explain_miss(
    q: MatchQuery<'_>,
    (scope, scan): (&types::Scope, &types::Scan),
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
    out: &mut Value,
) {
    literal_miss::attach_literal_miss(q, scope, scan, cancel, out);
    if relation_miss::attach_relation_miss(q, scope, paths, cancel, out)
        || kind_miss::attach_kind_miss(q, scope, paths, cancel, out)
    {
        return;
    }
    match exact_miss(q, scope, paths, cancel) {
        Some(miss) => miss.attach(out),
        None => {
            construct_miss::attach_construct_miss(q, scope, paths, cancel, out);
        }
    }
}

mod construct_miss;
mod continuations;
mod enclosing;
mod exact_miss;
mod gaps;
mod groups;
mod kind_miss;
mod literal_miss;
mod memo;
mod page_rows;
mod qualified;
mod query;
mod reads;
mod relation_miss;
mod render;
mod rows;
mod scan;
mod scope;
mod shared_scope;
mod snapshot;
mod standing;
mod stream;
mod types;
pub(super) use query::MatchQuery;
pub(super) use rows::{WINDOWED, is_lean};

#[cfg(test)]
mod interrupted_rescan_tests;
#[cfg(test)]
mod language_glob_tests;
#[cfg(test)]
mod literal_miss_tests;
#[cfg(test)]
mod memo_tests;

#[cfg(test)]
mod source_freshness_tests;

#[cfg(test)]
mod discovery_freshness_tests;

#[cfg(test)]
mod external_ignore_freshness_tests;

#[cfg(test)]
mod concurrent_scan_tests;

#[cfg(test)]
mod build_identity_tests;
#[cfg(test)]
mod demand_tests;
#[cfg(test)]
mod fill_tests;

#[cfg(test)]
mod page_rows_tests;

#[cfg(test)]
mod paged_window_tests;

#[cfg(test)]
mod unsaid_tests;

#[cfg(test)]
mod standing_tests;
