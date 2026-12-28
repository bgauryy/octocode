//! The page's rows: files ordered, shown rows projected, and each hit
//! annotated with its match keys and enclosing declaration.
use crate::local_search::local_search_query::View;
use octocode_engine::types::SearchSort;

use super::super::enclosing::{KeyPaths, annotate_enclosing};
use super::super::layout::{Layout, file_pagination};
use super::super::page_view::EntryFacts;
use super::super::rows::{HitWindow, merge_context_windows, project_match};
use super::super::types::SearchFile;
use super::super::verify::{Outlines, PageScope, Redacted};

use super::super::local_search_query;
use octocode_contract_types::LocalSearchQuery;
use octocode_runtime_base::execution::cancel::CancellationCheck;

/// The page's rows, projected and annotated: each hit's match keys and
/// enclosing declaration.
pub(super) struct Annotated {
    pub(super) files: Vec<SearchFile>,
    /// Shown values redaction changed.
    pub(super) shown_redacted: usize,
    /// Warnings the annotations add.
    pub(super) notes: Vec<String>,
}

/// Each whole hit line of `files` without its indentation (`minify`), as
/// the page cut priced it: a span or window row keeps its column's text.
fn minify_rows(files: &mut [SearchFile]) {
    for row in files
        .iter_mut()
        .flat_map(|file| file.matches.iter_mut().flatten())
    {
        if row.column.is_none() && row.window_start.is_none() {
            let shown = super::super::layout::minified(&row.value);
            if shown.len() < row.value.len() {
                row.value = shown.to_owned();
            }
        }
    }
}

/// Project the page's shown rows and annotate them (see [`Annotated`]).
pub(super) fn annotate_rows<'q>(
    scope: &PageScope<'q, impl CancellationCheck>,
    layout: &Layout,
    (scanned, facts): (Vec<octocode_engine::types::TextSearchFile>, &[EntryFacts]),
    redacted: &Redacted,
    outlines: Outlines,
    keys: KeyPaths,
) -> Annotated {
    let PageScope {
        query,
        output_root,
        expected_digest,
        security,
        outlines: saved,
        ..
    } = *scope;
    let (mut files, shown_redacted) =
        project_files(query, layout, (scanned, facts), redacted, &keys);
    let declaring = (!layout.list)
        .then(|| super::super::enclosing::declaring_symbol(query))
        .flatten();
    let mut notes = Vec::new();
    let minify = local_search_query::minify(query);
    if minify {
        minify_rows(&mut files);
    } else {
        keys.annotate(&mut files);
    }
    // A matchOnly row is the hit's text and place; content rows name its
    // owner, unless minified.
    let enclosing_note = if !local_search_query::names_rows(query) {
        None
    } else {
        annotate_enclosing(
            &mut files,
            declaring,
            output_root,
            expected_digest,
            outlines,
            security,
            saved,
        )
    };
    notes.extend(enclosing_note);
    Annotated {
        files,
        shown_redacted,
        notes,
    }
}

/// A file's time under the key `query`'s time order ranked it by;
/// `None` under any other order, or when the walk read no time.
fn sorted_at(
    query: &LocalSearchQuery,
    time: Option<std::time::SystemTime>,
) -> Option<super::super::types::SortedAt> {
    let key = local_search_query::sort_time_key(query)?;
    let seconds = match time?.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok()?,
        Err(before) => i64::try_from(before.duration().as_secs())
            .ok()?
            .checked_neg()?,
    };
    Some(super::super::types::SortedAt {
        key,
        time: octocode_runtime_base::civil_date::iso8601_secs(seconds),
    })
}

fn is_count_view(query: &LocalSearchQuery) -> bool {
    matches!(
        local_search_query::view(query),
        View::CountMatches | View::CountLines
    )
}

/// The runtime's own order (path), then `reverse`. The time orders arrive
/// from the engine with `reverse` applied. Every order the runtime
/// (re)establishes — path, traversal — is reversed here, as the schema
/// promises ("after sort, before pagination").
pub(crate) fn order_files(
    query: &LocalSearchQuery,
    files: &mut [octocode_engine::types::TextSearchFile],
) {
    let sort = local_search_query::sort(query);
    if sort == SearchSort::Path {
        files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    let engine_sorted = matches!(
        sort,
        SearchSort::Modified | SearchSort::Accessed | SearchSort::Created
    );
    if local_search_query::reverse(query).unwrap_or(false) && !engine_sorted {
        files.reverse();
    }
}

/// The page's file entries, and how many shown values were redacted.
/// `scanned` are the page's files ([`super::super::page_view::PageView`]),
/// `facts` what each entry knows of its rows on other pages.
fn project_files(
    query: &LocalSearchQuery,
    layout: &Layout,
    (scanned, facts): (Vec<octocode_engine::types::TextSearchFile>, &[EntryFacts]),
    redacted: &Redacted,
    keys: &KeyPaths,
) -> (Vec<SearchFile>, usize) {
    let match_only = local_search_query::view(query) == View::MatchOnly;
    let mut shown_redacted = 0usize;
    let mut slots = scanned.into_iter().map(Some).collect::<Vec<_>>();
    let files = layout
        .shown
        .iter()
        .filter_map(|(index, rows)| {
            Some((
                slots.get_mut(*index)?.take()?,
                rows.clone(),
                facts.get(*index)?,
            ))
        })
        // A file whose shown rows the page's check all left out (gone
        // since the scan) is no entry: the row's `fileErrors` names it.
        .filter(|(f, rows, _)| {
            layout.list || rows.start.min(f.matches.len()) < rows.end.min(f.matches.len())
        })
        .map(|(mut f, rows, facts)| {
            // One key per file, its line and column set per row.
            let mut key = (f.path, 0, 0);
            let end = rows.end.min(f.matches.len());
            let start = rows.start.min(end);
            let mut page_rows = f.matches[start..end].iter_mut().collect::<Vec<_>>();
            page_rows.sort_by_key(|m| (m.line, m.column));
            // Read each window before moving the hit's value into its output row.
            let mut hits = Vec::new();
            let shown = page_rows
                .into_iter()
                .map(|matched| {
                    (key.1, key.2) = (matched.line, matched.column);
                    if redacted.contains(&key) {
                        shown_redacted += 1;
                    }
                    if let Some(context) = layout.merge_context {
                        hits.push(HitWindow::of(matched, context));
                    }
                    project_match(matched, match_only)
                })
                .collect::<Vec<_>>();
            let shown = match layout.merge_context {
                Some(context) => {
                    hits.extend_from_slice(&facts.neighbours);
                    // One window per start line: the one covering most lines,
                    // so a neighbour never trims a line a match covers.
                    hits.sort_unstable_by_key(|hit| {
                        (
                            hit.line,
                            std::cmp::Reverse(hit.matched_last),
                            hit.first,
                            hit.last,
                        )
                    });
                    hits.dedup_by_key(|hit| hit.line);
                    // Keep each independently keyed hit addressable. The
                    // same neighbours still assign shared context once.
                    if keys.contains(&key.0) {
                        super::super::rows::context_rows(shown, context, &hits, false)
                    } else {
                        merge_context_windows(shown, context, &hits)
                    }
                }
                None => shown,
            };
            let span = (facts.start as usize, facts.end as usize);
            SearchFile {
                sorted_at: sorted_at(query, f.sort_time),
                declarations: Vec::new(),
                matches: (!layout.list).then_some(shown),
                total_occurrences: (local_search_query::view(query) == View::CountMatches)
                    .then_some(f.match_count),
                total_matched_lines: (local_search_query::view(query) == View::CountLines)
                    .then_some(f.match_count),
                // Under invertMatch a counted line holds no term, so no
                // term has a count of its own.
                term_counts: (is_count_view(query)
                    && !f.term_counts.is_empty()
                    && local_search_query::invert_match(query) != Some(true))
                .then_some(f.term_counts),
                pagination: file_pagination(layout, facts.total, span),
                next: None,
                path: key.0,
                match_keys: Vec::new(),
                lines: f.source.and_then(|source| source.lines),
            }
        })
        .collect::<Vec<_>>();
    (files, shown_redacted)
}
