//! Files grouped for the match stream: each file's match sizes (held rows,
//! or prices whose rows are rebuilt when a page shows them), or its listed
//! row; a page fills the slices of the files it shows ([`build_files`]).
use super::super::RowPaths;
use super::enclosing::{DECLARATIONS_FIELD_CHARS, FileView, view_of};
use super::page_rows::PageRows;
use super::query::MatchQuery;
use super::rows::{MatchRow, diag};
use super::scan::parser_extension;
use super::types::{Group, Grouped, Nesting, SKIP_CODES, ScannedFile, Scope};
use super::{file_list, row_chars};
use octocode_engine::num::saturating_u32;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::ToolError;
use octocode_syntax::structural::{FileMatches, StructuralDiagnostic};
use octocode_tools_shared::ast_rule::is_compile_failure;
use serde_json::json;

pub(super) fn group_files(
    q: MatchQuery<'_>,
    files: &[ScannedFile],
    row_paths: RowPaths<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<Grouped, ToolError> {
    let mut grouped = Grouped::default();
    let file_list = file_list(q);
    for (index, file) in files.iter().enumerate() {
        let ScannedFile {
            path,
            matches,
            diagnostics,
            status,
            recovered,
            recovered_bodies,
            ..
        } = file;
        // A file whose parser rejects the query cannot match it: it is outside
        // what the query applies to (`Inapplicable` counts it), not unread. A
        // query no candidate parses never reaches a scan (`resolve_scope`).
        let outside = status != "ok" && diagnostics.iter().any(is_compile_failure);
        match status.as_str() {
            "ok" => {
                grouped.parsed_files += 1;
                grouped.scanned_files += 1;
                grouped.first_parsed.get_or_insert_with(|| path.clone());
            }
            "skippedByPreFilter" => {
                grouped.scanned_files += 1;
            }
            _ if outside => {}
            _ => {
                if diagnostics
                    .iter()
                    .any(|diagnostic| SKIP_CODES.contains(&diagnostic.code.as_str()))
                {
                    // The scan counts it as a skip (`filesSkipped`).
                    grouped.skipped_files += 1;
                } else {
                    grouped.unevaluated_files += 1;
                }
            }
        }
        if *recovered {
            grouped.recovered.record(path.clone());
        }
        for body in recovered_bodies {
            grouped.recovered_bodies.record(path, body);
        }
        let total = matches.len();
        if total > 0 {
            grouped.total_matches += total as u64;
            grouped.groups.push(match matches {
                FileMatches::Held(held) if !file_list => {
                    let rows = held
                        .iter()
                        .map(|value| super::match_row(q, value, cancel))
                        .collect::<Result<Vec<_>, _>>()?;
                    let sizes = rows.iter().map(row_chars).collect();
                    let mut group = matched_group(path.clone(), sizes, row_paths);
                    group.held = Some(rows);
                    group
                }
                FileMatches::Priced(prices) if !file_list => {
                    let sizes = prices.iter().map(|price| *price as usize).collect();
                    let mut group = matched_group(path.clone(), sizes, row_paths);
                    group.priced = Some(index);
                    group
                }
                // A file view lists the file with its count; only a file
                // view's scan counts without pricing.
                _ => listed_file(q, path.clone(), total, row_paths),
            });
        }
        if !outside && (status != "ok" || !diagnostics.is_empty()) {
            // A literal prefilter can skip thousands of files. Preserve the
            // coverage fact once instead of one identical diagnostic for
            // every skipped path.
            grouped.diagnostics.extend(
                diagnostics
                    .iter()
                    .filter(|diagnostic| diagnostic.code != "structural.prefilter.skipped")
                    .map(diag),
            );
        }
    }
    Ok(grouped)
}

/// A `files`/`countMatches` view row: the file, with its count when asked;
/// sized as the entry string the response states it as
/// ([`octocode_runtime_base::response::groups::summary_strings`]), with its
/// path as delivered.
pub(super) fn listed_file(
    q: MatchQuery<'_>,
    path: String,
    total: usize,
    row_paths: RowPaths<'_>,
) -> Group {
    let row = if q.result_view().as_deref() == Some("countMatches") {
        json!({"path":path,"matchCount":total})
    } else {
        json!({"path":path})
    };
    let mut stated = [row.clone()];
    octocode_runtime_base::response::groups::summary_strings(&mut stated);
    // The entry's text with its shown path swapped for the delivered one.
    let chars = octocode_engine::json_size::utf16_units(&stated[0])
        .unwrap_or(0)
        .saturating_sub(octocode_engine::json_size::string_body_units(&path))
        + row_paths.chars(&path)
        + 1;
    Group {
        source_descriptors: Vec::new(),
        chars,
        sizes: Vec::new(),
        held: None,
        row,
        nested: Nesting::default(),
        priced: None,
    }
}

/// A file with matches of `sizes` (each row's size, held or priced): its
/// header is what it adds to each page its matches are on, sized with its
/// path as delivered.
fn matched_group(path: String, sizes: Vec<usize>, row_paths: RowPaths<'_>) -> Group {
    Group {
        source_descriptors: Vec::new(),
        chars: header_chars(&path, row_paths),
        sizes,
        held: None,
        row: json!({"path": path}),
        nested: Nesting::default(),
        priced: None,
    }
}

/// What the header of the file shown as `path` adds to each page its
/// matches are on: its path as delivered, its row's wrapper (with its
/// comma) and its `declarations` list ([`super::enclosing`]).
pub(super) fn header_chars(path: &str, row_paths: RowPaths<'_>) -> usize {
    row_paths.chars(path) + "{\"path\":\"\",\"matches\":[]},".len() + DECLARATIONS_FIELD_CHARS
}

/// A priced file changed after the scan priced it: its rows can no longer
/// be rebuilt as priced.
#[derive(Debug)]
pub(super) enum RebuildError {
    SourceChanged,
    Evidence(ToolError),
}

/// One file a page shows, built: its rows (each costing what the scan
/// priced it at), or the diagnostics of a match that did not finish this
/// time, and its outline ([`super::enclosing`]).
pub(super) struct Built {
    pub(super) rows: Result<std::sync::Arc<Vec<MatchRow>>, Vec<StructuralDiagnostic>>,
    pub(super) view: FileView,
}

/// Build the files of `groups` (a page's candidates, in order): a held
/// file's rows, or a priced file's rows rebuilt from its scanned bytes (see
/// [`octocode_syntax::structural::file_matches`]); every rebuilt row must
/// cost what the scan priced it at. A file whose scanned bytes did not
/// finish matching this time (an execution limit) is built without rows:
/// the page shows it as the scan shows a file its limit cut. The files
/// parse in parallel (one parse per shown file was the page's slowest
/// serial step). A file whose matches span pages parses once for them all
/// ([`PageRows`]).
pub(super) fn build_files(
    q: MatchQuery<'_>,
    scope: &Scope,
    files: &[ScannedFile],
    groups: &mut [Group],
    row_paths: RowPaths<'_>,
    page_rows: Option<PageRows<'_>>,
    cancel: &dyn CancellationCheck,
) -> Result<Vec<Built>, RebuildError> {
    let mut built = groups
        .iter_mut()
        .map(|group| {
            let held = group.held.take()?;
            let view = group.row["path"]
                .as_str()
                .map(|shown| view_of(scope, &row_paths.file(shown), None))
                .unwrap_or_default();
            Some(Built {
                rows: Ok(std::sync::Arc::new(held)),
                view,
            })
        })
        .collect::<Vec<_>>();
    let mut priced = groups
        .iter()
        .enumerate()
        .filter_map(|(slot, group)| group.priced.map(|index| (slot, index)))
        .collect::<Vec<_>>();
    // The scan priced only the matches on the scope's side of the
    // test-code line; the rebuild keeps the same ones (it counts nothing).
    let scoped = octocode_tools_shared::test_code::Scoped::of(q.test_code(), row_paths.paths);
    let workers = octocode_tools_shared::workers::workers(priced.len(), None);
    let rebuilt =
        octocode_tools_shared::workers::each_parallel(&mut priced, workers, |&mut (_, index)| {
            let file = &files[index];
            let rows = match page_rows.and_then(|rows| rows.get(&file.path)) {
                Some(rows) => Ok(Ok(rows)),
                None => rebuild_file(q, scope, file, (scoped.as_ref(), cancel)).map(|rows| {
                    rows.map(|rows| {
                        let rows = std::sync::Arc::new(rows);
                        if let Some(page_rows) = page_rows {
                            page_rows.keep(&file.path, std::sync::Arc::clone(&rows));
                        }
                        rows
                    })
                }),
            };
            let view = file
                .source
                .as_ref()
                .map(|(source, digest)| view_of(scope, source, Some(digest.as_str())))
                .unwrap_or_default();
            rows.map(|rows| Built { rows, view })
        });
    for ((slot, _), outcome) in priced.into_iter().zip(rebuilt) {
        groups[slot].priced = None;
        built[slot] = Some(outcome?);
    }
    Ok(built
        .into_iter()
        .map(|built| {
            built.unwrap_or(Built {
                rows: Err(Vec::new()),
                view: FileView::default(),
            })
        })
        .collect())
}

/// The rows of one priced file, each costing what the scan priced it at,
/// or the diagnostics of a match that did not finish this time.
fn rebuild_file(
    q: MatchQuery<'_>,
    scope: &Scope,
    file: &ScannedFile,
    (scoped, cancel): (
        Option<&octocode_tools_shared::test_code::Scoped>,
        &dyn CancellationCheck,
    ),
) -> Result<Result<Vec<MatchRow>, Vec<StructuralDiagnostic>>, RebuildError> {
    let (Some((source, digest)), FileMatches::Priced(prices)) = (&file.source, &file.matches)
    else {
        return Err(RebuildError::SourceChanged);
    };
    #[cfg(test)]
    super::page_rows::rebuilt(source);
    let matches = match octocode_syntax::structural::file_matches(
        source,
        &parser_extension(scope, source),
        None,
        q.rule().as_ref(),
        digest,
        octocode_runtime_base::security::SourceLimits::REAL.whole_source as u64,
        &|| cancel.check().is_err(),
    ) {
        Ok(octocode_syntax::structural::Rebuilt::Matches(matches)) => matches,
        Ok(octocode_syntax::structural::Rebuilt::Incomplete(diagnostics)) => {
            return Ok(Err(diagnostics));
        }
        Err(error) => {
            return Err(RebuildError::Evidence(super::super::errors::native_error(
                error,
            )));
        }
        Ok(octocode_syntax::structural::Rebuilt::Changed) => {
            return Err(RebuildError::SourceChanged);
        }
    };
    let rows = matches
        .iter()
        .filter(|m| scoped.is_none_or(|scoped| scoped.sides(source, m.start_line)))
        .map(|m| super::match_row(q, m, cancel))
        .collect::<Result<Vec<_>, _>>()
        .map_err(RebuildError::Evidence)?;
    let repriced = rows.iter().map(|row| saturating_u32(row_chars(row)));
    if !repriced.eq(prices.iter().copied()) {
        return Err(RebuildError::SourceChanged);
    }
    Ok(Ok(rows))
}

/// Whether the `index`-th of a file's `rows` keeps its start column: a row
/// on a line another starts on, or on a line read in byte windows, says
/// where on the line it is ([`show`]).
fn keeps_column(rows: &[MatchRow], index: usize, view: &FileView) -> bool {
    let line = |at: usize| rows.get(at).map(|row| row.node.start.0);
    line(index).is_some_and(|start| {
        keeps_column_of(
            start,
            (index.checked_sub(1).and_then(line), line(index + 1)),
            &view.long_lines,
        )
    })
}

/// Whether a row starting on `line`, between rows starting on `neighbors`
/// (the one before, the one after) in a file whose `long` lines are read in
/// byte windows, keeps its start column ([`keeps_column`]).
fn keeps_column_of(
    line: u32,
    (before, after): (Option<u32>, Option<u32>),
    long: &std::collections::BTreeSet<u32>,
) -> bool {
    before == Some(line) || after == Some(line) || long.contains(&line)
}

/// What a kept start column at 0-based `column` adds to a hit string
/// (` (col N)`).
fn column_tag_chars(column: u32) -> usize {
    " (col )".len()
        + octocode_runtime_base::num::one_based_column(column)
            .to_string()
            .len()
}

/// What the start column the `index`-th of a file's `rows` keeps
/// ([`keeps_column`]) adds to its published hit string (` (col N)`): its row
/// price leaves it out ([`super::stated_chars`]). A row with its captures
/// ([`super::rows::is_lean`]) keeps its whole range, priced with it.
pub(super) fn column_chars(rows: &[MatchRow], index: usize, view: &FileView) -> usize {
    match rows.get(index) {
        Some(row)
            if row.value.as_object().is_some_and(super::rows::is_lean)
                && keeps_column(rows, index, view) =>
        {
            column_tag_chars(row.node.start.1)
        }
        _ => 0,
    }
}

/// [`column_chars`] of the `index`-th of a file's rows, each starting on
/// `lines` (in order), at 0-based `column`, in a file whose `long` lines are
/// read in byte windows, for a row that states no end column.
pub(super) fn column_chars_at(
    lines: &[u32],
    index: usize,
    column: u32,
    long: &std::collections::BTreeSet<u32>,
) -> usize {
    let line = |at: usize| lines.get(at).copied();
    match line(index) {
        Some(start)
            if keeps_column_of(
                start,
                (index.checked_sub(1).and_then(line), line(index + 1)),
                long,
            ) =>
        {
            column_tag_chars(column)
        }
        _ => 0,
    }
}

/// `group`'s row with the matches `slice` a page shows of its file's `rows`,
/// each naming the declaration it sits in from `outline`, the file's
/// ([`Outline::annotate`](super::enclosing::Outline::annotate)), listed before them. Positions are ordered by
/// source. Check the neighbors in the whole file, including across page
/// cuts, so each match on a shared line can be located.
pub(super) fn show(
    group: &mut Group,
    rows: &[MatchRow],
    slice: std::ops::Range<usize>,
    view: &FileView,
) {
    let outline = view.outline.as_ref();
    let page = &rows[slice.clone()];
    group.nested = nesting(page);
    let mut shown = slice
        .map(|index| {
            let row = &rows[index];
            let mut value = row.value.clone();
            if keeps_column(rows, index, view) {
                octocode_tools_shared::same_line::mark(&mut value);
            }
            (row.node.start, value)
        })
        .collect::<Vec<_>>();
    if let Some(declarations) = outline.and_then(|outline| {
        let mut placed = shown
            .iter_mut()
            .map(|(start, value)| (*start, value))
            .collect::<Vec<_>>();
        outline.annotate(&mut placed)
    }) {
        group.row["declarations"] = declarations;
    }
    group.row["matches"] = shown.into_iter().map(|(_, value)| value).collect();
    group.source_descriptors.clear();
    for descriptor in page
        .iter()
        .filter_map(|row| row.source_descriptors.as_ref())
    {
        if !group
            .source_descriptors
            .iter()
            .any(|known| std::sync::Arc::ptr_eq(known, descriptor))
        {
            group
                .source_descriptors
                .push(std::sync::Arc::clone(descriptor));
        }
    }
}

/// How `rows` (one file's, in any order) nest: each row inside another
/// (a node within another's extent; of two with one extent, the later),
/// and the kinds of the innermost rows inside one, which enclose no other.
fn nesting(rows: &[MatchRow]) -> Nesting {
    let mut order = (0..rows.len()).collect::<Vec<_>>();
    // Outer before inner: by start, then the later end first.
    order.sort_by(|&a, &b| {
        let (a, b) = (&rows[a].node, &rows[b].node);
        a.start.cmp(&b.start).then(b.end.cmp(&a.end))
    });
    let mut open: Vec<usize> = Vec::new();
    let mut inside = vec![false; rows.len()];
    let mut encloses = vec![false; rows.len()];
    for index in order {
        let node = &rows[index].node;
        while open
            .last()
            .is_some_and(|&outer| rows[outer].node.end < node.end)
        {
            open.pop();
        }
        if let Some(&outer) = open.last() {
            inside[index] = true;
            encloses[outer] = true;
        }
        open.push(index);
    }
    Nesting {
        inside: inside.iter().filter(|inside| **inside).count(),
        innermost: (0..rows.len())
            .filter(|&index| inside[index] && !encloses[index])
            .filter_map(|index| rows[index].node.kind.clone())
            .collect(),
    }
}
