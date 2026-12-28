//! What a pinned remote `ranges` read leaves unread of the declarations it
//! touches, and the saved reads that return exactly those lines.
//!
//! A read that shows part of a declaration names it and its unread lines,
//! wherever the read sits: from its head, inside it, to its last line,
//! across declarations, or inside a nested one (the declarations around it
//! too). The lines are offered as continued work (`next.readSpans`), which
//! publication saves behind a cursor, so the read they continue is what
//! remembers the shown lines: a replayed remainder carries `readProgress`,
//! and only a fresh read discloses (`view::render`). That ends every walk
//! and is complete: the declarations named are closed over what the read
//! and its remainders show ([`cut`]), so each declaration the walk touches
//! is read whole, each line once.
use super::super::extraction::merge_ranges;
use super::{
    FetchCall, LineRange, LocalFetchQuery, LocalFetchResult, NextCalls, ReadView, Source,
    line_read, local_fetch_query as query,
};
use crate::declarations::file_document;
use octocode_contract_types::{ReadProgress, ReadProgressUnit};
use octocode_runtime_base::contracts::query_limits::local_fetch::RANGES_MAX_ITEMS;

/// The declarations of `source` an explicit range read can leave partly
/// unread: each one's name line through its last line, over several lines,
/// read from the same sealed text as a block read. None for a `block` or
/// match read (they widen to whole declarations or windows), a read of every
/// line, or an unsupported or recovered parse (it cannot establish a span).
pub(super) fn declarations(q: &LocalFetchQuery, source: &Source<'_>) -> Vec<LineRange> {
    if query::block(q) || !query::has_ranges(q) || query::has_matches(q) {
        return vec![];
    }
    let ranges = merge_ranges(query::line_ranges(q));
    if matches!(ranges.as_slice(), [range] if range.start <= 1 && range.end >= source.total_lines)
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
    let mut spans: Vec<LineRange> = document
        .declarations
        .iter()
        .map(|d| LineRange {
            start: d.selection_range.start.line as usize + 1,
            end: d.range.end.line as usize + 1,
        })
        .filter(|span| span.end > span.start && span.end <= source.total_lines)
        .collect();
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    spans.dedup();
    spans
}

/// The range of `covered` (ordered, disjoint, adjacent ranges merged) at or
/// after `line`'s position: the one that holds `line` when any does.
fn from_line(covered: &[LineRange], line: usize) -> Option<&LineRange> {
    covered.get(covered.partition_point(|range| range.end < line))
}

/// Whether `covered` shows a line of `span`.
fn touches(covered: &[LineRange], span: &LineRange) -> bool {
    from_line(covered, span.start).is_some_and(|range| range.start <= span.end)
}

/// Whether `covered` shows every line of `span`.
fn holds(covered: &[LineRange], span: &LineRange) -> bool {
    from_line(covered, span.start)
        .is_some_and(|range| range.start <= span.start && span.end <= range.end)
}

/// The declarations among `spans` a read showing `shown` (ordered, adjacent
/// ranges merged) leaves lines of unread, innermost first and siblings in
/// order: each one `shown` touches and does not hold, then each one what
/// those cover touches and does not hold, until none is added. Nested
/// declarations add none in the second step (one inside a named
/// declaration is held by it); two that overlap without nesting do. So
/// every declaration the read and the reads of these lines touch lies
/// inside what they cover.
fn cut(spans: &[LineRange], shown: &[LineRange]) -> Vec<LineRange> {
    let mut named = vec![false; spans.len()];
    let mut covered = shown.to_vec();
    loop {
        let added: Vec<&LineRange> = spans
            .iter()
            .zip(named.iter_mut())
            .filter(|(span, named)| !**named && touches(&covered, span) && !holds(&covered, span))
            .map(|(span, named)| {
                *named = true;
                span
            })
            .collect();
        if added.is_empty() {
            break;
        }
        covered = merge_ranges(
            covered
                .into_iter()
                .chain(added.into_iter().cloned())
                .collect(),
        );
    }
    let blocks: Vec<&LineRange> = spans
        .iter()
        .zip(&named)
        .filter_map(|(span, &named)| named.then_some(span))
        .collect();
    // The named declarations holding each one (itself among them).
    let depth = |inner: &LineRange| {
        blocks
            .iter()
            .filter(|outer| outer.start <= inner.start && inner.end <= outer.end)
            .count()
    };
    let mut ordered = blocks.clone();
    ordered.sort_by_cached_key(|span| (std::cmp::Reverse(depth(span)), span.start, span.end));
    ordered.into_iter().cloned().collect()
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

/// The ranges of each read of the lines `blocks` (innermost first) leave
/// unread past `shown`: one per block, of its unread lines no earlier read
/// returns, split at the most ranges one read holds. Together they return
/// each unread line once; the first reads the innermost declaration's.
fn remainders(blocks: &[LineRange], shown: &[LineRange]) -> Vec<Vec<LineRange>> {
    let mut claimed = shown.to_vec();
    let mut reads = Vec::new();
    for block in blocks {
        let own = gaps(block, &claimed);
        if own.is_empty() {
            continue;
        }
        reads.extend(own.chunks(RANGES_MAX_ITEMS).map(<[LineRange]>::to_vec));
        claimed = merge_ranges(claimed.into_iter().chain(own).collect());
    }
    reads
}

pub(super) fn disclose(
    q: &LocalFetchQuery,
    result: &mut LocalFetchResult,
    declarations: &[LineRange],
) {
    if result.out_of_range || result.continued || result.error.is_some() {
        return;
    }
    let more = result.pagination.as_ref().is_some_and(|page| page.has_more);
    let compact = result.view == Some(ReadView::Compact);
    // A cursor owns every selected line, even declarations starting on
    // a later page; the remainder owns only lines outside that selection.
    // Compact gutters can skip lines, so compare against original ranges.
    if (compact || more) && !declarations.is_empty() {
        let selected = merge_ranges(query::line_ranges(q));
        let blocks = cut(declarations, &selected);
        if blocks.is_empty() {
            return;
        }
        warn(result, &blocks, &selected);
        // An unpaged compact read recovers its exact selection beside them.
        let reads = if compact && !more {
            merge_ranges(blocks.iter().cloned().chain(selected).collect())
                .chunks(RANGES_MAX_ITEMS)
                .map(<[LineRange]>::to_vec)
                .collect()
        } else {
            remainders(&blocks, &selected)
        };
        offer(q, result, &reads);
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
    let shown = merge_ranges(result.source_line_ranges.clone());
    // Besides the declarations, the blocks a `block` read widened to.
    let mut spans = declarations.to_vec();
    spans.extend(result.blocks.iter().map(|block| LineRange {
        start: block.doc_start_line.unwrap_or(block.line),
        end: block.end_line,
    }));
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    spans.dedup();
    let blocks = cut(&spans, &shown);
    if blocks.is_empty() {
        return;
    }
    warn(result, &blocks, &shown);
    // A paged read's own pages read on from here.
    if !more {
        offer(q, result, &remainders(&blocks, &shown));
    }
}

/// One warning per block: its span and every line of it `shown` leaves
/// unread.
fn warn(result: &mut LocalFetchResult, blocks: &[LineRange], shown: &[LineRange]) {
    for block in blocks {
        let unread = gaps(block, shown)
            .iter()
            .map(query::named_range)
            .collect::<Vec<_>>()
            .join(", ");
        result.warnings.push(format!(
            "Block {}. Unread {unread}.",
            query::named_range(block)
        ));
    }
}

/// The saved reads (`next.readSpans`, `readSpans2`, …) of exactly `reads`:
/// content, no pattern, no `block`, each at the first line of its own
/// selection. Continued work: its cursor replays it, and it discloses
/// nothing again. A row whose `[hits]` index already leads there keeps it.
fn offer(q: &LocalFetchQuery, result: &mut LocalFetchResult, reads: &[Vec<LineRange>]) {
    let saved: Vec<FetchCall> = reads
        .iter()
        .filter_map(|ranges| {
            let mut read = line_read(q, ranges)?;
            query::set_progress(
                &mut read,
                Some(ReadProgress {
                    offset: 0,
                    unit: ReadProgressUnit::Lines,
                }),
            );
            Some(FetchCall::continued(read))
        })
        .collect();
    if saved.is_empty() {
        return;
    }
    let next = result.next.get_or_insert_with(NextCalls::default);
    if next.read_spans.is_empty() {
        next.read_spans = saved;
    }
}
