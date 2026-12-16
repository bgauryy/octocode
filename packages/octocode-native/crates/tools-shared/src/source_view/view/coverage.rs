//! First-page coverage of a remote declaration read. Compare original source
//! ranges on each cut so the notice and its pinned read fit with the page.
use super::super::extraction::merge_ranges;
use super::{
    FetchCall, LineRange, LocalFetchQuery, LocalFetchResult, NextCalls, ReadView, Source,
    line_read, local_fetch_query as query,
};
use crate::declarations::file_document;
use octocode_contract_types::ReadProgressUnit;

/// Declarations an explicit range read stops inside: for each range, the
/// innermost declaration holding its last line and every declaration whose
/// name line it holds, each kept while no range reads its last line. That
/// holds wherever a range starts: at the head, inside the body, or in an
/// earlier declaration. A read that reaches a declaration's last line is
/// the shape of the read of a cut's unread lines, so it discloses nothing
/// and following those reads ends. Use the same sealed text as a block
/// read. An unsupported or recovered parse cannot establish a tail.
pub(super) fn bounded(q: &LocalFetchQuery, source: &Source<'_>) -> Vec<LineRange> {
    if query::block(q) || !query::has_ranges(q) || query::has_matches(q) {
        return vec![];
    }
    let ranges = merge_ranges(query::line_ranges(q));
    // A contiguous read through EOF reads the last line of each declaration
    // it overlaps.
    if matches!(ranges.as_slice(), [range] if range.end >= source.total_lines)
        || super::compact::too_large(&source.text)
    {
        return vec![];
    }
    let Some(document) = file_document(&source.text, query::path(q)) else {
        return vec![];
    };
    if !document.error_lines.is_empty() {
        return vec![];
    }
    let spans: Vec<(usize, usize)> = document
        .declarations
        .iter()
        .map(|d| {
            (
                d.selection_range.start.line as usize + 1,
                d.range.end.line as usize + 1,
            )
        })
        .filter(|&(start, end)| end > start && end <= source.total_lines)
        .collect();
    let read = |line: usize| ranges.iter().any(|r| r.start <= line && line <= r.end);
    let mut cut: Vec<(usize, usize)> = ranges
        .iter()
        .flat_map(|r| {
            let entered = spans
                .iter()
                .filter(move |&&(start, _)| r.start <= start && start <= r.end);
            entered.chain(crate::declarations::innermost_by(&spans, r.end, |&span| {
                span
            }))
        })
        .copied()
        .filter(|&(_, end)| !read(end))
        .collect();
    cut.sort_unstable();
    // A nested declaration is named by the one around it; siblings, even
    // adjacent ones, are each their own block.
    let mut blocks: Vec<LineRange> = Vec::new();
    for (start, end) in cut {
        match blocks.last_mut() {
            Some(outer) if start <= outer.end => outer.end = outer.end.max(end),
            _ => blocks.push(LineRange { start, end }),
        }
    }
    blocks
}

/// The gaps inside a span, including any tail. Source ranges are ordered
/// and disjoint, with omission markers already removed.
fn gaps(span: &LineRange, shown: &[LineRange]) -> Vec<LineRange> {
    let mut at = span.start;
    let mut missing = Vec::new();
    for range in shown {
        if range.start > span.end {
            break;
        }
        if range.start > at {
            missing.push(LineRange {
                start: at,
                end: range.start - 1,
            });
        }
        at = at.max(range.end.saturating_add(1));
    }
    if at <= span.end {
        missing.push(LineRange {
            start: at,
            end: span.end,
        });
    }
    missing
}

pub(super) fn disclose(q: &LocalFetchQuery, result: &mut LocalFetchResult, bounded: &[LineRange]) {
    if result.out_of_range || result.continued || result.error.is_some() {
        return;
    }
    let more = result.pagination.as_ref().is_some_and(|page| page.has_more);
    let compact = result.view == Some(ReadView::Compact);
    // A cursor owns every selected line, even declarations starting on
    // a later page. A separate read owns only gaps outside that selection.
    // Compact gutters can skip lines, so compare against original ranges.
    if (compact || more) && !bounded.is_empty() {
        let selected = merge_ranges(query::line_ranges(q));
        let mut missing = Vec::new();
        for span in bounded {
            let outside = gaps(span, &selected);
            if !outside.is_empty() {
                result.warnings.push(unread(span, &outside));
                missing.extend(outside);
            }
        }
        if missing.is_empty() {
            return;
        }
        // An unpaged compact read can recover the full exact selection.
        // Never duplicate the pending pages of a paginated selection.
        if compact && !more {
            missing.extend(selected);
        }
        if let Some(read) = line_read(q, &merge_ranges(missing)) {
            offer(result, read);
        }
        return;
    }
    if compact && (query::has_ranges(q) || query::block(q)) {
        return;
    }
    if result.source_line_ranges.is_empty()
        || result
            .pagination
            .as_ref()
            .is_some_and(|page| page.unit == ReadProgressUnit::Bytes)
    {
        return;
    }
    let mut missing = Vec::new();
    let blocks = result.blocks.iter().map(|block| LineRange {
        start: block.doc_start_line.unwrap_or(block.line),
        end: block.end_line,
    });
    // A span this page shows a line of, whichever line: a range may start
    // inside a declaration.
    for span in bounded.iter().cloned().chain(blocks) {
        if !result
            .source_line_ranges
            .iter()
            .any(|r| r.start <= span.end && span.start <= r.end)
        {
            continue;
        }
        let unread_lines = gaps(&span, &result.source_line_ranges);
        if unread_lines.is_empty() {
            continue;
        }
        result.warnings.push(unread(&span, &unread_lines));
        if !more {
            missing.extend(unread_lines);
        }
    }
    // Adjacent gaps of sibling blocks read as one range.
    if let Some(read) = line_read(q, &merge_ranges(missing)) {
        offer(result, read);
    }
}

fn unread(span: &LineRange, missing: &[LineRange]) -> String {
    let unread = missing
        .iter()
        .map(query::named_range)
        .collect::<Vec<_>>()
        .join(", ");
    format!("Block {}. Unread {unread}.", query::named_range(span))
}

/// Preserve an existing recovery for a withheld or oversized line.
fn offer(result: &mut LocalFetchResult, read: LocalFetchQuery) {
    result
        .next
        .get_or_insert_with(NextCalls::default)
        .read
        .get_or_insert_with(|| FetchCall::needed(read));
}
