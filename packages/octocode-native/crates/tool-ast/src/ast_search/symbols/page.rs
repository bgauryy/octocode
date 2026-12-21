use super::super::RowPaths;
use super::ast_search_query_symbols;
use super::rows::group_by_file;
use super::select::SymbolSet;
use octocode_contract_types::{StructureSearchChannel, StructureSearchQuerySymbols};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, insert_next};
use octocode_runtime_base::response::symbol_outline::declaration_rows;
use octocode_tools_shared::leads::skipped;
use serde_json::{Value, json};

/// One page of `set`.
pub(crate) fn render_page(
    q: &StructureSearchQuerySymbols,
    set: &SymbolSet,
    row_paths: RowPaths<'_>,
    response_window: Option<usize>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<Value, octocode_runtime_base::response::result::ToolError> {
    // A page without a snapshot pins nothing: it pages the current outline,
    // as `match` and structureSearch do; only a snapshot that no longer
    // matches is stale.
    if ast_search_query_symbols::continues(q)
        && ast_search_query_symbols::snapshot(q).is_some_and(|given| given != set.snapshot)
    {
        return Ok(octocode_runtime_base::response::result::stale_snapshot(
            octocode_runtime_base::response::result::restart_query(
                ToolId::StructureSearch,
                &octocode_runtime_base::response::result::query_row(q, &[]),
            ),
        ));
    }
    let (skipped, truncated) = (set.skipped, set.truncated);
    let first_page = !ast_search_query_symbols::continues(q);
    let unreadable = set.walk_errors.0 > 0;
    let unproven = octocode_tools_shared::test_code::unread_note(&set.test_code_unread);
    let incomplete = truncated || skipped > 0 || unreadable || unproven.is_some();
    // Every scan cut continues ([`scan_window::expand_scan`]): a cut by the
    // scan time budget resumes after the files this window outlined
    // (`scanOffset`), so it is offered once the page that ends the window's
    // listing is reached ([`SymbolPage::ends_listing`]).
    let expand_scan = crate::ast_search::scan_window::expand_scan(truncated, set.scan_resume);
    let mut out = json!({"operation":"symbols","filesSkipped":skipped,"diagnostics":outline_diagnostics(set)});
    if first_page
        && let Some(unread) = unread_diagnostic(&set.unread_extensions)
        && let Some(diagnostics) = out["diagnostics"].as_array_mut()
    {
        diagnostics.push(unread);
    }
    octocode_runtime_base::response::paging::set_partial(&mut out, incomplete || set.recovered);
    // What the pass scanned and what its testCode scope left out are facts
    // of the whole pass, stated once, on page 1, as its `skippedPaths` are
    // (below); a later page states its own declarations.
    if first_page {
        if let Some(fields) = out.as_object_mut() {
            fields.shift_insert(1, "filesScanned".to_owned(), json!(set.files_scanned));
        }
        if let Some(excluded) = set.test_code_excluded.stated() {
            out["testCodeExcluded"] = json!(excluded);
        }
    }
    if let Some(note) = unproven {
        octocode_runtime_base::response::paging::mark_partial(
            &mut out,
            octocode_runtime_base::response::paging::PartialReason::FilesUnevaluated,
            &[note],
        );
    }
    // Each coverage cut names itself, so a partial final page (no `next`)
    // still says why it is partial.
    for (cut, reason) in [
        (truncated, crate::ast_search::scan_window::CUT_REASON),
        (
            skipped > 0 || unreadable,
            octocode_runtime_base::response::paging::PartialReason::FilesSkipped,
        ),
        (
            set.recovered,
            octocode_runtime_base::response::paging::PartialReason::ParseRecovered,
        ),
    ] {
        if cut {
            octocode_runtime_base::response::paging::mark_partial(&mut out, reason, &[]);
        }
    }
    // What the walk skipped is disclosed like localSearch does, once, on
    // page 1; an empty outline leads over it in `note_skipped`. What the
    // exact entries left out is a fact of the whole result, so page 1
    // states it once with its lead.
    if first_page
        && let Some(shown) = set.skipped_paths.as_ref().and_then(|paths| {
            skipped::grouped(
                paths.entries.iter().cloned(),
                true,
                paths.sampled == Some(true),
            )
        })
    {
        out["skippedPaths"] = serde_json::to_value(shown).unwrap_or_default();
    }
    let (notice, suppressed) = set
        .suppressed
        .as_ref()
        .filter(|_| first_page)
        .map(|hidden| hidden.disclosure(q))
        .unzip();
    octocode_runtime_base::response::paging::push_warnings(
        &mut out,
        set.kinds_left_out
            .as_ref()
            .filter(|_| first_page)
            .map(|left_out| left_out.notice(q))
            .into_iter()
            .chain(notice)
            .chain((first_page && !set.unmatched_terms.is_empty()).then(|| {
                format!(
                    "symbolFilter matched no declaration for: {}.",
                    set.unmatched_terms.join(", ")
                )
            }))
            .chain(octocode_runtime_base::policy::include::parent_glob_warning(
                &ast_search_query_symbols::include(q),
                &ast_search_query_symbols::exclude(q).unwrap_or_default(),
            )),
    );
    // The page's rows fill what the row's other fields, all stated by now
    // but the cut's own, leave of the response window.
    let budget = super::super::rows_budget(
        response_window,
        (
            &octocode_runtime_base::response::result::query_row(q, &[]),
            row_paths.policy(),
        ),
        octocode_engine::json_size::utf16_units(&out).unwrap_or(0),
        q.include_provenance == Some(true),
    );
    let cut = SymbolPage::of(q, set, budget);
    let rows = &set.declarations[cut.range.clone()];
    // A directory outline groups rows under their file, like `match` results,
    // so each path is written once instead of on every declaration; a file
    // outline names its file once. Rows are outline rows (see
    // `response::symbol_outline`).
    if set.directory || rows.iter().any(|row| row.get("path").is_some()) {
        out["files"] = Value::Array(group_by_file(rows, row_paths));
    } else {
        out["path"] = json!(row_paths.delivered(&set.path));
        out["symbols"] = Value::Array(declaration_rows(rows));
    }
    // A scan window's file notes follow its declarations once. The response
    // stage can page a long file list without delaying the first declarations.
    if cut.next.is_none() && !set.diagnostics.is_empty() {
        let mut notes = set.diagnostics.clone();
        if let Some(Value::Array(mut diagnostics)) = out
            .as_object_mut()
            .and_then(|fields| fields.shift_remove("diagnostics"))
        {
            notes.append(&mut diagnostics);
        }
        out["diagnostics"] = Value::Array(notes);
    }
    out["pagination"] = cut.pagination;
    // `limit` bounds top-level declarations, each shown with its members, so
    // the rows returned can exceed it: say so where a limit meets members.
    if q.limit.is_some() && rows.len() > cut.top_level {
        octocode_runtime_base::response::paging::push_warnings(
            &mut out,
            [format!(
                "limit counts top-level declarations: {} shown with {} members.",
                cut.top_level,
                rows.len() - cut.top_level
            )],
        );
    }
    if skipped > 0 || unreadable {
        octocode_runtime_base::response::paging::terminal_limit(
            &mut out,
            octocode_runtime_base::response::paging::PartialReason::FilesSkipped,
            &[],
        );
    }
    // The page that ends the rows within a depth bound says its `next`
    // turns to the rows below it, which its rows count (`members N`).
    if cut.ends_listing
        && let Some(below) = set.below
        && let Some(depth) = ast_search_query_symbols::max_depth(q)
    {
        octocode_runtime_base::response::paging::push_warnings(
            &mut out,
            [format!(
                "Declarations to maxDepth {depth} end here; next lists the {} below them, counted on each row as members N.",
                below.rows
            )],
        );
    }
    // A scan cut resumes once the rows the outline lists first are served:
    // with a depth bound, before the rows below it. The final member page
    // also offers the identical resume for a reader following one call at a time.
    let expand_scan = expand_scan.filter(|_| cut.ends_listing || cut.next.is_none());
    attach_symbol_leads(q, set, &mut out, cut.next, expand_scan, suppressed);
    // No declaration and nothing left to outline: empty, a partial outline
    // too (its reasons say what it missed); a scan its time cut reads on.
    if set.declarations.is_empty() && !truncated {
        out["status"] = json!("empty");
        // No file passed `extensions`, and nothing skipped could: the filter
        // is why, not what the files declare. A filter no extractor reads is
        // its diagnostic's to explain.
        let only = ast_search_query_symbols::extensions(q);
        if only.is_set()
            && set.files_scanned == 0
            && set.skipped_paths.is_none()
            && !incomplete
            && !only.all_in(&set.unread_extensions)
        {
            let query = octocode_runtime_base::response::result::query_row(q, &[]);
            only.explain_miss(&mut out, &query, (0, false));
        } else {
            octocode_runtime_base::response::result::add_hints(
                &mut out,
                [empty_hint(q, set.files_scanned)],
            );
        }
    }
    super::super::evidence::attach_page(&mut out, &set.source_descriptors, cancel)?;
    Ok(out)
}

/// The top-level rows of one symbols page.
struct SymbolPage {
    /// The page's rows (with their members) in the declarations.
    range: std::ops::Range<usize>,
    /// Top-level rows the page holds (`limit` counts these).
    top_level: usize,
    /// The outline row the next page starts at, while rows are left.
    next: Option<usize>,
    /// The page ends the rows the outline lists first: all of them, or with
    /// a depth bound, the rows within it.
    ends_listing: bool,
    /// Its pagination block.
    pagination: Value,
}

impl SymbolPage {
    /// The top-level rows from `q`'s row offset that fill `budget`, at most
    /// `limit` on page 1; each with its members, and with a
    /// depth bound the rows within it and the rows below it on pages of
    /// their own. A page past the end is empty.
    fn of(q: &StructureSearchQuerySymbols, set: &SymbolSet, budget: usize) -> Self {
        use octocode_runtime_base::response::pages::PageFacts;
        let declarations = &set.declarations;
        let limit = q
            .limit
            .map_or(usize::MAX, |limit| {
                octocode_engine::num::saturating_usize(limit.get())
            })
            .max(1);
        let offset = ast_search_query_symbols::row_offset(q);
        // The rows within a depth bound end where the rows below it start.
        let listed = set.below.map_or(set.spans.len(), |below| {
            set.spans
                .iter()
                .take_while(|span| span.start < below.start)
                .count()
        });
        let first = set
            .spans
            .iter()
            .position(|span| span.start >= offset)
            .filter(|_| offset < declarations.len());
        let Some(first) = first else {
            let end = declarations.len();
            return Self {
                range: end..end,
                top_level: 0,
                next: None,
                ends_listing: true,
                pagination: PageFacts::open(end, 0, false)
                    .with_total(end)
                    .out_of_range(offset > 0 && offset >= end)
                    .to_value(),
            };
        };
        let stop = if first < listed {
            listed
        } else {
            set.spans.len()
        };
        let mut used = 0usize;
        let mut last = first;
        while last < stop {
            let size = set.sizes[last];
            if last > first && (last - first >= limit || used.saturating_add(size) > budget) {
                break;
            }
            used = used.saturating_add(size);
            last += 1;
        }
        let range = set.spans[first].start..set.spans[last - 1].end;
        let more = range.end < declarations.len();
        Self {
            top_level: last - first,
            next: more.then_some(range.end),
            // The rows listed first end with the last row within a depth
            // bound (the rows below it follow), else with the outline.
            ends_listing: match set.below {
                Some(_) => first < listed && last == listed,
                None => !more,
            },
            pagination: PageFacts::open(range.start, range.len(), more)
                .with_total(declarations.len())
                .to_value(),
            range,
        }
    }
}

/// The diagnostic that names `extensions` no extractor outlines. A document
/// (Markdown, JSON, YAML, TOML) has an outline in localFetch.
fn unread_diagnostic(extensions: &std::collections::BTreeSet<String>) -> Option<Value> {
    let documents = extensions.iter().any(|extension| {
        octocode_runtime_base::content::DocumentFormat::of(&format!("file.{extension}")).is_some()
    });
    crate::ast_search::extension_filter::unread_diagnostic(
        crate::ast_search::extension_filter::UNSUPPORTED_LANGUAGE,
        (
            "symbols has no declaration extractor for",
            "files: none was outlined.",
        ),
        extensions,
        if documents {
            "Check document headings and keys or search the text directly."
        } else {
            "Search the text or map file names to a grammar with parserGlobs."
        },
    )
}

/// The outline's diagnostics plus what its scan cut: a truncated candidate
/// scan, and files no page outlines.
fn outline_diagnostics(set: &SymbolSet) -> Vec<Value> {
    let mut diagnostics = Vec::new();
    if set.truncated {
        let message = "Candidate scan stopped at its time or memory budget; files beyond it were not outlined.";
        diagnostics.push(json!({"code":"structural.scan.truncated","message":message}));
    }
    if set.skipped > 0 {
        let mut skipped = json!({
            "code":"symbols.filesSkipped",
            "message":format!("terminalLimit: {} not outlined (parse byte limit, encoding or read failure); no page reaches those declarations.", octocode_engine::text::counted(set.skipped, "file", "files")),
        });
        // A file too large to parse is still searched and read as text: the
        // skip says how, once, as a match's skip of it does.
        let too_large = set.diagnostics.iter().any(|diagnostic| {
            diagnostic["message"]
                .as_str()
                .is_some_and(|message| message.starts_with(TOO_LARGE_SKIP))
        });
        if let Some(recovery) = too_large
            .then(|| {
                octocode_tools_shared::ast_rule::diagnostic_recovery(
                    "structural.file.tooLarge",
                    None,
                )
            })
            .flatten()
        {
            skipped["recovery"] = json!(recovery);
        }
        diagnostics.push(skipped);
    }
    diagnostics
}

/// The scan's code of a file skipped because it is too large to parse, which
/// starts its skip row's message.
const TOO_LARGE_SKIP: &str = "graph.scan.fileTooLarge:";

/// `next`: the next page, the scan resume (`expand_scan`, given on the page
/// that ends the window's listing), and the outline's leads (references and
/// text search on page 1).
fn attach_symbol_leads(
    q: &StructureSearchQuerySymbols,
    set: &SymbolSet,
    out: &mut Value,
    next: Option<usize>,
    expand_scan: Option<crate::ast_search::scan_window::ScanWindow>,
    suppressed: Option<Value>,
) {
    let first_page = !ast_search_query_symbols::continues(q);
    // A later page fills the budget: `limit` sized page 1 only.
    if let Some(next) = next
        && let Some(lead) = octocode_runtime_base::response::collection::continued_page(
            ToolId::StructureSearch,
            octocode_runtime_base::response::result::query_row(q, &["limit"]),
            "rowOffset",
            next,
            &[("snapshot", json!(set.snapshot))],
        )
    {
        out["calls"] = octocode_runtime_base::response::collection::walk_calls(
            ToolId::StructureSearch,
            None,
            lead,
        );
    }
    if let Some(window) = expand_scan {
        if let Some(scan_offset) = std::num::NonZeroU64::new(u64::from(window.scan_offset)) {
            let expand = StructureSearchQuerySymbols {
                row_offset: None,
                limit: None,
                scan_offset: Some(scan_offset),
                snapshot: set.scan_pin.as_deref().and_then(|pin| pin.parse().ok()),
                ..q.clone()
            };
            insert_next(
                &mut out["calls"],
                StructureSearchChannel::ExpandScan,
                Continuation::continued_query(expand),
            );
        }
        crate::ast_search::scan_window::mark_resumed(out);
    }
    // The kinds that declare an exact name lead first; the names an exact
    // entry cut follow, a list past the schema's item bound in
    // `broadenSearch2`, ….
    if first_page {
        let broaden = set
            .kinds_left_out
            .iter()
            .map(|left_out| left_out.lead(q))
            .chain(suppressed);
        for lead in broaden {
            octocode_runtime_base::response::result::place_numbered(out, "broadenSearch", lead);
        }
    }
    if let Some(lead) = set.text_search.as_ref().filter(|_| first_page) {
        out["calls"]["findText"] = lead.clone();
    }
}

/// What an empty outline searched: the name (when asked) and the file count.
fn empty_hint(q: &StructureSearchQuerySymbols, files_scanned: usize) -> String {
    let named = ast_search_query_symbols::name_filter(q)
        .map(|filter| {
            let names = filter
                .entries
                .iter()
                .map(|entry| entry.text.as_str())
                .collect::<Vec<_>>();
            format!("named {} ", names.join(", "))
        })
        .unwrap_or_default();
    let files = if files_scanned == 1 { "file" } else { "files" };
    format!("0 declarations {named}in {files_scanned} {files}.")
}
