//! The match page a query renders: its page of the stream, coverage diagnostics,
//! warnings and partial reasons, and why an empty page is empty.
use super::continuations::{anchor_line, attach_match_continuations, tree_lead};
use super::gaps::{ScopeGaps, SkippedWalk};
use super::query::MatchQuery;
use super::reads::row_file;
use super::rows::diag;
use super::snapshot::WindowStart;
use super::stream::StreamPage;
use super::types::{
    Group, Grouped, Scan, ScanCut, Scope, recovered_bodies_notice, recovered_notice,
};
use serde_json::{Value, json};

/// What the literal prefilter says of an empty scan, in the terms of the
/// `filesScanned` beside it: the `scanned` files were read (parsed, or
/// found to lack a literal every match needs and so not parsed), and
/// `unparsed` of them are the latter.
fn prefilter_note(unparsed: u32, scanned: u32) -> String {
    use octocode_engine::text::counted;
    if unparsed >= scanned {
        format!(
            "No scanned file spells a literal every match needs: {} read as text, none parsed.",
            counted(u64::from(scanned), "file", "files")
        )
    } else {
        format!(
            "{unparsed} of {} scanned lack a literal every match needs and were not parsed.",
            counted(u64::from(scanned), "file", "files")
        )
    }
}

/// Scan-level coverage diagnostics the per-file groups do not carry. The
/// prefilter's count is the scan's census, said on the scan's first `page`
/// like the rest of it: a later page of the same scan (same snapshot)
/// reads the same files, while a scan window starts its own page 1. The
/// count only explains a result with no match (the skipped files hold none
/// by construction); beside matches it is an optimisation note that decides
/// no next call, so it is not said. `scanned` is the row's `filesScanned`.
pub(super) fn scan_diagnostics(
    scope: &Scope,
    scan: &Scan,
    first_page: bool,
    (has_matches, scanned): (bool, u32),
) -> Vec<Value> {
    let mut diagnostics = vec![];
    if scan.skipped_by_prefilter > 0 && first_page && !has_matches {
        diagnostics.push(json!({
            "code":"structural.prefilter.skipped",
            "severity":"info",
            "stage":"scan",
            "message":prefilter_note(scan.skipped_by_prefilter, scanned),
        }));
    }
    diagnostics.extend(scan.diagnostics.iter().map(diag));
    if budget_cut(scan) {
        let message =
            "Candidate scan stopped at its time budget; files beyond it were not evaluated.";
        diagnostics.push(json!({
            "code":"structural.scan.truncated",
            "severity":"warning",
            "stage":"scan",
            "message":message,
            "path":scope.canonical.to_string_lossy()
        }));
    }
    diagnostics
}

/// The scan stopped at its time budget before its scope ended, not because
/// its page filled: files past it are a coverage gap until a window reads
/// them.
fn budget_cut(scan: &Scan) -> bool {
    scan.truncated && !scan.filled
}

/// The answer is empty or partial, so what it did not search (the grammar
/// it inferred, the grammars and formats it skipped) qualifies it. A window
/// its page filled is pagination of an answer with matches, as a whole one
/// is: `limit` and the response window decide where pages end, never what
/// the answer states.
fn qualified(grouped: &Grouped, scan: &Scan) -> bool {
    grouped.total_matches == 0 || budget_cut(scan)
}

pub(super) fn render_match_page(
    (build, q): (&str, MatchQuery<'_>),
    scope: &Scope,
    scan: &Scan,
    mut grouped: Grouped,
    snapshot: &str,
    gaps: ScopeGaps,
    presentation: (
        &StreamPage,
        Census,
        super::super::RowPaths<'_>,
        super::stream::Bounds,
    ),
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<Value, octocode_runtime_base::response::result::ToolError> {
    let (page, census, row_paths, bounds) = presentation;
    let truncated = scan.truncated;
    let mut diagnostics = octocode_tools_shared::ast_rule::group_diagnostics(merge_diagnostics(
        std::mem::take(&mut grouped.diagnostics),
        scan_diagnostics(
            scope,
            scan,
            !q.continues(),
            (grouped.total_matches > 0, grouped.scanned_files),
        ),
    ));
    let diagnosed = !diagnostics.is_empty();
    let unread = super::scope::UnreadExtensions::of(q, scope, scan);
    diagnostics.extend(unread.diagnostics(q));
    let groups = std::mem::take(&mut grouped.groups);
    // A window that ends before its scope does (its page filled, or its
    // time ran out) has no final count: `pagination.total` is a floor
    // (`countScope: loaded`), as a text search's traversal states it. The
    // window that ends the scope counts every window's rows.
    let floor = scan.truncated;
    let start = super::snapshot::listed_before(q);
    // The rows this window lists: in the file views its files, else its
    // stream's matches (past what the window before listed of a file it
    // ended inside, up to where this one ends inside one).
    let listed = if super::file_list(q) {
        groups.len() as u64
    } else {
        bounds.total(&groups) as u64
    };
    let page_groups = &groups[page.window.clone()];
    let more = page.more;
    let mut out = if floor {
        json!({})
    } else if super::file_list(q) {
        json!({"matchCount": grouped.total_matches.saturating_add(start.before)})
    } else {
        json!({"matchCount": listed.saturating_add(start.before)})
    };
    // Matches name their files, whose grammar is plain: the inferred
    // grammar qualifies only an answer that is empty or partial.
    if let Some(inferred) = &scope.inferred
        && qualified(&grouped, scan)
    {
        out["inferredLanguage"] = json!(inferred);
    }
    if let Some(excluded) = scan.test_code_excluded.stated() {
        out["testCodeExcluded"] = json!(excluded);
    }
    if !groups.is_empty() {
        let rows = listed_rows(page_groups, row_paths);
        // A file view names each directory once per group of its files,
        // where that is shorter than every full path, as the page was cut
        // ([`super::stream::file_page`]); localSearch's file views do too.
        out["files"] = Value::Array(if super::file_list(q) {
            octocode_runtime_base::response::groups::group_rows(
                &rows,
                super::stream::listed_order(q),
            )
            .unwrap_or(rows)
        } else {
            rows
        });
        out["pagination"] = page.pagination.clone();
        if floor {
            out["pagination"]["countScope"] = json!("loaded");
        }
    }
    if !diagnostics.is_empty() {
        out["diagnostics"] = json!(diagnostics);
    }
    // A file past a limit of its own is named by its diagnostic; the query
    // over each half of it is a call that can answer for it.
    if let Some([first, rest]) = source_limit_leads(q, scope, &diagnostics) {
        out["calls"]["narrowSearch"] = first;
        out["calls"]["narrowRest"] = rest;
    }
    let first_page = !q.continues();
    if first_page && let Some(paths) = &census.skipped_paths {
        out["skippedPaths"] = paths.clone();
    }
    // A content window its page filled read only the files its pages need:
    // its first page says how far the scan got (`filesScanned`, beside the
    // matches so far in `pagination`) and leads to the countMatches view of
    // the same rule, the call that counts the whole scope; the exact total
    // arrives on the page where the scan ends.
    let progress = first_page && scan.filled && !super::file_list(q);
    if progress {
        out["filesScanned"] = json!(grouped.scanned_files);
    }
    octocode_runtime_base::response::paging::push_warnings(
        &mut out,
        octocode_runtime_base::policy::include::parent_glob_warning(
            &q.include().unwrap_or_default(),
            &q.exclude().unwrap_or_default(),
        ),
    );
    octocode_runtime_base::response::paging::push_warnings(
        &mut out,
        nested_warning(q, page_groups),
    );
    // The scan's census, said on its first page; a later page of the same
    // scan repeats nothing (a scan window reads other files).
    if first_page {
        census.write(&mut out);
    }
    // An empty page explains itself, skipped walks included; the matches of
    // a page that has some are those of the walk the defaults left, so the
    // skipped files of the grammar are named once, beside them, with their
    // lead.
    let mut include_skipped = None;
    if groups.is_empty() {
        include_skipped = explain_empty(
            q,
            &mut out,
            EmptyFacts {
                parsed: grouped.parsed_files,
                scanned: grouped.scanned_files,
                withheld: scan.skipped.withheld.total(),
                diagnosed,
                only: &scope.only,
                unreadable: unread.all,
            },
            gaps,
        );
    } else if let Some(skipped) = gaps.skipped {
        include_skipped = Some(skipped);
    }
    // The coverage cuts are the scan's: each page names them; page 1 and
    // the last page, which no next page explains, add the notes.
    mark_coverage_cuts(&mut out, scan, &grouped, first_page || !more);
    // No row and nothing left to read: empty, a partial scan too when its
    // coverage was cut (its reasons say what it missed, every file of it
    // included); a scan its time cut reads on.
    let empty = groups.is_empty() && !more && !budget_cut(scan);
    if empty {
        out["status"] = json!("empty");
        // An empty row is its empty list and what the scan covered
        // (`filesScanned`, skipped grammars, diagnostics): the counter that
        // says zero again is dropped, as localSearch drops it.
        if let Some(data) = out.as_object_mut() {
            data.shift_remove("matchCount");
            data.shift_insert(0, "files".to_owned(), Value::Array(Vec::new()));
        }
    }
    // The next window counts on after this one's rows, and lists the file
    // this one ended inside from where its pages stopped.
    // A window that ends inside a file binds its pin to this build, whose
    // matches of that file the next window's carry counts.
    let listed_through = scan.listed_through.clone().unwrap_or_default();
    let pin = super::snapshot::counted(
        match scan.page_split {
            Some(_) => super::snapshot::built(&listed_through, build),
            None => listed_through,
        },
        WindowStart {
            before: start.before.saturating_add(listed),
            carry: scan.page_split.map_or(0, u64::from),
        },
    );
    attach_match_continuations(
        q,
        &mut out,
        ScanCut {
            truncated,
            filled: scan.filled,
            resume: scan.scan_resume,
            pin: &pin,
        },
        page.next_row.map(super::query::Move::Row),
        snapshot,
    )?;
    // After the page leads, which replace the calls.
    if progress && let Some(count) = super::continuations::count_lead(q) {
        out["calls"]["countMatches"] = count;
    }
    // After the page leads, which replace `next`.
    if let Some(skipped) = include_skipped {
        skipped.attach(&mut out);
    }
    if empty {
        attach_syntax_lead(q, scope, &mut out, grouped.first_parsed.as_deref());
    }
    // A first window with no match and no page after it says how each pattern
    // parsed, beside the syntax lead: a reader compares the two in one step.
    // A scan that parsed no file because none spells the pattern's literals
    // has no node to compare a shape with: its prefilter note is the answer.
    let text_absent = grouped.parsed_files == 0 && scan.skipped_by_prefilter > 0;
    if groups.is_empty() && !more && q.scan_offset() == 0 && !text_absent {
        attach_pattern_shapes(q, scope, &mut out);
    }
    attach_window_reads(&mut out);
    attach_source_evidence(&mut out, page_groups, cancel)?;
    Ok(out)
}

/// The reads of the rows this page shows only the head of
/// ([`super::WINDOWED`]): each one's lines in its file, as a localSearch
/// page reads the lines of its windows
/// ([`octocode_tools_shared::leads::window_reads`]).
fn attach_window_reads(out: &mut Value) {
    let files = out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| {
            let path = file["path"].as_str()?;
            let spans = file["matches"]
                .as_array()?
                .iter()
                .filter_map(|row| {
                    let line = u32::try_from(row["line"].as_u64()?).ok()?;
                    // The last line the row's clipped text holds.
                    let end = u32::try_from(row[super::WINDOWED].as_u64()?).ok()?;
                    Some((line, end.max(line)))
                })
                .collect::<std::collections::BTreeSet<_>>();
            (!spans.is_empty()).then(|| (path.to_owned(), spans))
        })
        .collect::<Vec<_>>();
    for (channel, call) in octocode_tools_shared::leads::window_reads::window_reads(files) {
        out["calls"][channel] = call;
    }
}

/// The narrower calls, one per half, for the first file the diagnostics name
/// as past a source limit.
fn source_limit_leads(
    q: MatchQuery<'_>,
    scope: &Scope,
    diagnostics: &[Value],
) -> Option<[Value; 2]> {
    let path = diagnostics
        .iter()
        .filter(|d| d["code"] == super::continuations::SOURCE_LIMIT_CODE)
        .find_map(|d| d["path"].as_str())?;
    let file = if std::path::Path::new(path).is_absolute() {
        std::path::PathBuf::from(path)
    } else {
        scope.canonical.join(path)
    };
    super::continuations::narrow_leads(q, &file, path)
}

/// Mark each coverage cut of the scan as a partial reason on every page, so
/// a page read alone says why it is partial; the note that explains an
/// unproven test-code verdict is said where `stated` (page 1, beside the
/// census, and the final page). Match pages are pagination, never a
/// coverage cut.
fn mark_coverage_cuts(out: &mut Value, scan: &Scan, grouped: &Grouped, stated: bool) {
    use octocode_runtime_base::response::paging::PartialReason;
    let skips = scan.skips;
    let skipped = skips.0 + skips.1 + skips.2 > 0
        || grouped.skipped_files > 0
        || scan.walk_errors.skipped > 0;
    let recovered = grouped.recovered.count > 0 || grouped.recovered_bodies.count > 0;
    let unproven = octocode_tools_shared::test_code::unread_note(&scan.test_code_unread);
    if let Some(note) = unproven {
        let notes = if stated { vec![note] } else { Vec::new() };
        octocode_runtime_base::response::paging::mark_partial(
            out,
            PartialReason::FilesUnevaluated,
            &notes,
        );
    }
    for (cut, reason) in [
        (budget_cut(scan), super::super::scan_window::CUT_REASON),
        (skipped, PartialReason::FilesSkipped),
        (recovered, PartialReason::ParseRecovered),
        (
            grouped.unevaluated_files > 0,
            PartialReason::FilesUnevaluated,
        ),
    ] {
        if cut {
            octocode_runtime_base::response::paging::mark_partial(out, reason, &[]);
        }
    }
}

/// The message stating how `pattern` parsed.
fn shape_note(pattern: &str, shape: &str) -> String {
    format!("Pattern `{pattern}` parsed as {shape}.")
}

/// One `structural.pattern.shape` note per pattern the rule spells, nested
/// ones included, in each grammar the scope reads
/// ([`super::scope::push_by_grammar`]); a pattern spelled twice is stated
/// once.
fn attach_pattern_shapes(q: MatchQuery<'_>, scope: &Scope, out: &mut Value) {
    let grammars = super::scope::read_grammars(scope);
    let patterns = q.patterns();
    let found = grammars
        .iter()
        .map(|(_, extension)| {
            patterns
                .iter()
                .filter_map(|found| {
                    let pattern = found.written()?;
                    let shape = octocode_syntax::structural::pattern_shape(pattern, extension)?;
                    Some(json!({
                        "code": "structural.pattern.shape",
                        "severity": "info",
                        "stage": "match",
                        "message": shape_note(pattern.text(), &shape),
                    }))
                })
                .collect()
        })
        .collect();
    super::scope::push_by_grammar(out, &grammars, found);
}

/// An empty match leads to the syntax tree where the query's node shape is
/// compared with the source: the file a single-file scope names, else a
/// near miss, the line of a parsed file that spells the query's anchor.
/// Another file of a directory is no near miss, and a declaration pattern's
/// near miss is the declaration of its kind and name, beside the rule
/// listing its kind ([`super::exact_miss::exact_miss`]).
fn attach_syntax_lead(
    q: MatchQuery<'_>,
    scope: &Scope,
    out: &mut Value,
    first_parsed: Option<&str>,
) {
    let near = first_parsed
        .and_then(|path| row_file(scope, &json!({"path": path})))
        .and_then(|file| anchor_line(q, scope, &file).map(|line| (file, Some(line))));
    let tree = if scope.is_file {
        // A file that did not parse (no grammar reads its name) has no tree.
        first_parsed.map(|_| near.unwrap_or_else(|| (scope.canonical.clone(), None)))
    } else {
        near.filter(|_| super::exact_miss::pattern_declaration(q, scope).is_none())
    };
    if let Some(lead) = tree.and_then(|(file, line)| tree_lead(q, scope, &file, line)) {
        out["calls"]["viewSyntax"] = lead;
    }
}

fn attach_source_evidence(
    out: &mut Value,
    groups: &[Group],
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<(), octocode_runtime_base::response::result::ToolError> {
    let mut projection = octocode_runtime_base::response::source_evidence::ProjectionBudget::new(
        octocode_runtime_base::response::source_evidence::ProjectionLimits::default(),
    );
    let descriptors = octocode_runtime_base::response::source_evidence::merge_descriptors(
        groups
            .iter()
            .flat_map(|group| &group.source_descriptors)
            .map(AsRef::as_ref),
        &mut projection,
        cancel,
    )?;
    super::super::evidence::attach_page(out, &descriptors, cancel)
}

/// The files' diagnostics plus the scan's: the scan repeats the diagnostics
/// of the files it cut short, and each file keeps one.
/// What the diagnostics a page of this scan states take, with their field:
/// the scan's and its files', grouped as [`render_match_page`] lists them.
pub(super) fn diagnostics_chars(
    q: MatchQuery<'_>,
    scope: &Scope,
    scan: &Scan,
    grouped: &Grouped,
) -> usize {
    let mut diagnostics = octocode_tools_shared::ast_rule::group_diagnostics(merge_diagnostics(
        grouped.diagnostics.clone(),
        scan_diagnostics(
            scope,
            scan,
            !q.continues(),
            (grouped.total_matches > 0, grouped.scanned_files),
        ),
    ));
    diagnostics.extend(super::scope::UnreadExtensions::of(q, scope, scan).diagnostics(q));
    if diagnostics.is_empty() {
        return 0;
    }
    octocode_engine::json_size::utf16_units(&Value::Array(diagnostics)).unwrap_or(0)
        + ",\"diagnostics\":".len()
}

pub(super) fn merge_diagnostics(mut diagnostics: Vec<Value>, scan: Vec<Value>) -> Vec<Value> {
    for diagnostic in scan {
        if !diagnostics.iter().any(|known| {
            known["code"] == diagnostic["code"]
                && known["path"] == diagnostic["path"]
                && known["message"] == diagnostic["message"]
        }) {
            diagnostics.push(diagnostic);
        }
    }
    diagnostics
}

/// Each `path` in `value` named as the response names it: the census holds
/// absolute paths, which the response stage renames
/// ([`octocode_runtime_base::response::paths::shown_paths`]).
fn name_paths_as_shown(value: &mut Value, paths: &octocode_runtime_base::policy::path::PathPolicy) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                match field {
                    Value::String(path) if key == "path" => {
                        *path = octocode_runtime_base::response::paths::shown_path(paths, path);
                    }
                    field => name_paths_as_shown(field, paths),
                }
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| name_paths_as_shown(item, paths)),
        _ => {}
    }
}

/// What a scan's first page carries besides its rows: what the walk left
/// out (`skippedPaths`, on its first window's), the static notes (files
/// without a grammar, recovered parses, how to narrow a multi-page set),
/// which the response stage says once, and the counts of what the rule did
/// not search: per grammar it does not compile in, and per format no
/// grammar reads.
/// The page cut charges page 1 for it ([`Census::page`]), so page 1 and
/// its census fit the window every later page fills.
pub(super) struct Census {
    skipped_paths: Option<Value>,
    /// `skipped_paths` as the response names its paths
    /// ([`octocode_runtime_base::response::paths::shown_path`]): what page 1
    /// is charged for it.
    shown_skipped_paths: Option<Value>,
    notices: Vec<String>,
    /// Source files per grammar the query does not compile in.
    skipped_grammars: Option<Value>,
    /// Files per format no grammar reads (json, toml, markdown).
    skipped_formats: Option<Value>,
    /// How to narrow a set over one page, once the cut says it is.
    narrow: Option<String>,
}

impl Census {
    pub(super) fn of(
        q: MatchQuery<'_>,
        (scope, paths): (&Scope, &octocode_runtime_base::policy::path::PathPolicy),
        scan: &Scan,
        grouped: &Grouped,
    ) -> Result<Self, octocode_runtime_base::response::result::ToolError> {
        use octocode_tools_shared::leads::skipped;
        let cut = budget_cut(scan);
        // The grammars this scan reads decide which files no grammar parses
        // leave absence unproven: the census warning counts them, and each is
        // its own `unparsed` entry beside the causes below.
        let read = octocode_tools_shared::leads::unparsed::SourceTypes::read_by(
            scope.language.as_deref().or(scope.inferred.as_deref()),
        );
        // What the walk left out is disclosed once, in `skippedPaths`, like
        // localSearch's walk: what its ignore, dot and default-exclude rules
        // skipped, and what no flag lifts (withheld entries, read errors).
        // Once per scan: on its first window (every window walks from the
        // first candidate, so a later one would repeat it).
        let skipped_paths = if q.scan_offset() == 0 {
            let skips = skipped::ledger_entries(
                &scope.canonical,
                &scan.skipped,
                (&scan.walk_errors).into(),
            );
            let walked = skipped::skipped_paths(skips, false, cut)?;
            let unparsed = skipped::unparsed_paths(scan.unparsed.skipped(Some(&read)), cut)?;
            skipped::appended(walked, unparsed)
                .map(|paths| serde_json::to_value(paths).unwrap_or_default())
        } else {
            None
        };
        // The files no grammar parses and the skipped counts are the walk's
        // to this window's end, and each window walks from the first
        // candidate: the first window says them, and the final window, whose
        // walk met every file, says them whole; a window between would repeat
        // them.
        let whole = q.scan_offset() == 0 || !scan.truncated;
        // The files of a known format no grammar reads are counted apart
        // from the source files of a grammar the query does not compile in:
        // the first hold no source, the second hold source left unsearched.
        // The first window's `skippedPaths` (above) names each such file
        // while they are few, so its warning counts them and names none
        // again; a later final window publishes no `skippedPaths`, so its
        // warning names examples.
        let (unparsed, skipped_formats) = if q.scan_offset() == 0 {
            scan.unparsed
                .disclosed_beside_paths(&super::types::SEARCH, Some(&read), None)
        } else if whole {
            scan.unparsed
                .disclosed(&super::types::SEARCH, Some(&read), None)
        } else {
            (None, None)
        };
        // A file scope's one file is named by its diagnostic, whose recovery
        // (`parser`) is its lead: the notice leads to `parserGlobs`, which is
        // for directories.
        let unparsed = unparsed.filter(|_| !scope.is_file);
        // `parser` narrowed the walk to one grammar's files: a file of
        // another format is outside the request, so no count of it is
        // stated; a file of that grammar the query does not compile in
        // (`.ts` beside a JSX pattern) still is.
        let named = q.language().is_some();
        // Files of other formats and grammars beside matches did not change
        // the answer: their counts qualify an empty or partial one.
        let qualifies = qualified(grouped, scan);
        let skipped_formats = skipped_formats.filter(|_| !named && qualifies);
        let skipped_grammars = ((whole || named) && qualifies)
            .then(|| grouped.skipped_grammars.clone())
            .flatten();
        let notices = [
            unparsed,
            grouped.uncompiled.clone(),
            recovered_notice(&grouped.recovered),
            recovered_bodies_notice(&grouped.recovered_bodies),
        ]
        .into_iter()
        .flatten()
        .collect();
        let shown_skipped_paths = skipped_paths.as_ref().map(|value| {
            let mut shown = value.clone();
            name_paths_as_shown(&mut shown, paths);
            shown
        });
        Ok(Self {
            skipped_paths,
            shown_skipped_paths,
            notices,
            skipped_grammars,
            skipped_formats,
            narrow: None,
        })
    }

    /// The characters this census adds to page 1, with `narrow` among its
    /// notes.
    fn chars(&self, narrow: Option<&str>) -> usize {
        let mut census = serde_json::Map::new();
        if let Some(paths) = &self.shown_skipped_paths {
            census.insert("skippedPaths".to_owned(), paths.clone());
        }
        if let Some(counts) = &self.skipped_grammars {
            census.insert("skippedGrammars".to_owned(), counts.clone());
        }
        if let Some(counts) = &self.skipped_formats {
            census.insert("skippedFormats".to_owned(), counts.clone());
        }
        let notes = self
            .notices
            .iter()
            .map(String::as_str)
            .chain(narrow)
            .collect::<Vec<_>>();
        if !notes.is_empty() {
            census.insert("warnings".to_owned(), json!(notes));
        }
        if census.is_empty() {
            return 0;
        }
        octocode_engine::json_size::utf16_units(&census).unwrap_or(0)
    }

    /// The file views' page from `q`'s row offset, a window's first page charged
    /// this census. A set that fills more than one page names its size on
    /// page 1 (the response window and `limit` decide, as they cut every
    /// page): that note is charged too, its page count written at its
    /// widest (a page per match), and then states the count of the cut it
    /// was charged in. The cut depends on the scan alone, so every page of
    /// it cuts alike.
    pub(super) fn page(
        &mut self,
        q: MatchQuery<'_>,
        scan: &Scan,
        grouped: &Grouped,
        (budget, start, row_paths): (usize, WindowStart, super::super::RowPaths<'_>),
    ) -> StreamPage {
        let listed = super::stream::listed(&grouped.groups, row_paths);
        let cut = |census| super::stream::file_page(q, &listed, (budget, census, start.before));
        let page = cut(self.chars(None));
        // A caller who set `limit` chose the page size: advice to read fewer
        // is noise; a window's pages count no final total, and the windows
        // before this one are counted, not paged here.
        let narrows = q.limit().is_none() && !scan.truncated && start == WindowStart::default();
        // A page over the budget is split into parts: its page count is not
        // the walk's number of calls, so none is stated.
        if !narrows || page.pages <= 1 || page.oversized {
            return page;
        }
        let files = grouped.groups.len();
        let widest = narrowing_notice(grouped.total_matches, files, grouped.total_matches);
        let page = cut(self.chars(Some(&widest)));
        self.narrow = (!page.oversized)
            .then(|| narrowing_notice(grouped.total_matches, files, page.pages as u64));
        page
    }

    /// The characters this census adds to a content walk's first page,
    /// with the narrowing note when its matches, each priced as the scan
    /// priced it (without the declaration it names, which only adds), fill
    /// more than one page. A content walk continues by row offset, so no
    /// page count is stated.
    pub(super) fn content_chars(
        &mut self,
        q: MatchQuery<'_>,
        scan: &Scan,
        grouped: &Grouped,
        (budget, start): (usize, WindowStart),
    ) -> usize {
        let plain = self.chars(None);
        let narrows = q.limit().is_none() && !scan.truncated && start == WindowStart::default();
        let rows = grouped
            .groups
            .iter()
            .map(|group| group.chars + group.sizes.iter().sum::<usize>())
            .sum::<usize>();
        if !narrows || rows.saturating_add(plain) <= budget {
            return plain;
        }
        let note = format!(
            "{} matches in {} fill more than one page; to read fewer, narrow the rule (pattern, has, inside, not) or the scope (include, extensions, exclude, a deeper path); where they are or how many: view \"paths\" or \"countMatches\", without rows.",
            grouped.total_matches,
            octocode_engine::text::counted(grouped.groups.len() as u64, "file", "files")
        );
        let chars = self.chars(Some(&note));
        self.narrow = Some(note);
        chars
    }

    /// Write the census on its page.
    fn write(self, out: &mut Value) {
        for notice in self.notices.into_iter().chain(self.narrow) {
            octocode_runtime_base::response::paging::push_notice(out, notice);
        }
        if let Some(counts) = self.skipped_grammars {
            out["skippedGrammars"] = counts;
        }
        if let Some(counts) = self.skipped_formats {
            out["skippedFormats"] = counts;
        }
    }
}

/// A rule that names no node (no `kind` or `pattern` the node must be)
/// matches every node that satisfies it, so each node around a hit whose
/// text or descendants satisfy it too (a `regex` tests a node's whole
/// text): when the page's rows nest, the warning counts the rows inside
/// another and names the innermost kinds, the nodes a `kind` would keep.
fn nested_warning(q: MatchQuery<'_>, page_groups: &[Group]) -> Option<String> {
    if q.rule().as_ref().is_none_or(names_node) {
        return None;
    }
    let inside = page_groups
        .iter()
        .map(|group| group.nested.inside)
        .sum::<usize>();
    if inside == 0 {
        return None;
    }
    let kinds = page_groups
        .iter()
        .flat_map(|group| group.nested.innermost.iter().map(String::as_str))
        .collect::<std::collections::BTreeSet<_>>();
    let innermost = if kinds.is_empty() {
        String::new()
    } else {
        format!(
            " (innermost here: {})",
            kinds.into_iter().collect::<Vec<_>>().join(", ")
        )
    };
    let lie = if inside == 1 { "lies" } else { "lie" };
    Some(format!(
        "{} on this page {lie} inside another match: a rule with no kind or pattern also matches every node around a hit (regex tests a node's whole text); add kind to keep one node per hit{innermost}.",
        octocode_engine::text::counted(inside as u64, "match", "matches")
    ))
}

/// Whether `rule` fixes the node it matches by kind or pattern: itself, an
/// `all` member, or every `any` branch.
fn names_node(rule: &Value) -> bool {
    rule.get("kind").is_some()
        || rule.get("pattern").is_some()
        || rule["all"]
            .as_array()
            .is_some_and(|all| all.iter().any(names_node))
        || rule["any"]
            .as_array()
            .is_some_and(|any| !any.is_empty() && any.iter().all(names_node))
}

/// How a match set of `matches` in `files` that fills `pages` pages is
/// narrowed before every page is read.
fn narrowing_notice(matches: u64, files: usize, pages: u64) -> String {
    format!(
        "{matches} matches in {} fill {pages} pages; to read fewer, narrow the rule (pattern, has, inside, not) or the scope (include, extensions, exclude, a deeper path); where they are or how many: view \"paths\" or \"countMatches\", without rows.",
        octocode_engine::text::counted(files as u64, "file", "files")
    )
}

/// The file rows of a page, each path as delivered.
fn listed_rows(page_groups: &[Group], row_paths: super::super::RowPaths<'_>) -> Vec<Value> {
    page_groups
        .iter()
        .map(|group| {
            let mut row = group.row.clone();
            if let Some(path) = row["path"].as_str() {
                row["path"] = json!(row_paths.delivered(path));
            }
            row
        })
        .collect()
}

/// What an empty match page read: the files that parsed and the files read
/// (parsed, or skipped by the anchor prefilter), and whether any diagnostic
/// already explains it.
pub(super) struct EmptyFacts<'a> {
    pub(super) parsed: u32,
    pub(super) scanned: u32,
    /// Entries the security path policy withheld from the walk.
    pub(super) withheld: usize,
    /// A file or the scan itself raised a diagnostic.
    pub(super) diagnosed: bool,
    /// The query's `extensions`.
    pub(super) only: &'a super::super::extension_filter::ExtensionFilter,
    /// No file of any of them could be read: a diagnostic says so.
    pub(super) unreadable: bool,
}

/// The hints and leads of a page without files: no file of the requested
/// grammar parsed (the pattern is not the cause), or the files read hold no
/// match.
pub(super) fn explain_empty(
    q: MatchQuery<'_>,
    out: &mut Value,
    facts: EmptyFacts<'_>,
    gaps: ScopeGaps,
) -> Option<SkippedWalk> {
    // Earlier windows may have parsed what this one did not.
    let unparsed = facts.parsed == 0 && !facts.diagnosed && q.scan_offset() == 0;
    // include/exclude left the walk no file: the globs, not the grammar, are
    // why nothing parsed, unless a skipped walk holds the files. Globs that
    // matched only files the path policy withholds say that instead.
    let nothing = unparsed && facts.scanned == 0 && gaps.skipped.is_none();
    let glob_miss = nothing && (q.include().is_some() || q.exclude().is_some());
    if unparsed && facts.unreadable {
        out["filesScanned"] = json!(facts.scanned);
    } else if nothing && facts.only.is_set() {
        facts
            .only
            .explain_miss(out, &q.to_value(), (facts.withheld, false));
    } else if glob_miss {
        octocode_runtime_base::response::result::add_hints(
            out,
            [octocode_runtime_base::policy::include::glob_miss_hint(
                facts.withheld,
                &q.include().unwrap_or_default(),
                &q.exclude().unwrap_or_default(),
            )],
        );
        if let Some(listing) = q.path().and_then(|path| {
            octocode_tools_shared::leads::files_listing::scope_listing(
                &path,
                Default::default(),
                q.include_ignored() == Some(true),
                !q.default_excludes(),
            )
        }) {
            out["calls"]["viewTree"] = listing;
        }
    } else if unparsed {
        let language = q
            .language()
            .map_or_else(String::new, |language| format!(" {language}"));
        octocode_runtime_base::response::result::add_hints(
            out,
            [format!("No{language} file under this path was parsed.")],
        );
    } else if (facts.scanned > 0 || facts.diagnosed) && q.content().is_none() {
        // `matchCount: 0` and `filesScanned` state the coverage (none, when
        // every candidate was refused: its diagnostic says why); a hint
        // only names what the scan skipped. Inline source is no walk: its
        // one source is the row's own `content`.
        out["filesScanned"] = json!(facts.scanned);
    }
    // The grammars the scope does hold, each a query that runs: the direct
    // fix, ahead of lifting what the walk skipped.
    if unparsed && let Some(repair) = gaps.repair {
        out["calls"]["repair"] = repair;
    }
    // Attached once the row's status is settled: the status picks the
    // sentence's channel.
    gaps.skipped
}
