//! A streamed window's page mapped back to the whole file: positions,
//! totals, digest, out-of-range pages and continuations.

use super::window::{Selection, WindowSpan};
use super::{Streamed, WINDOW_LINES, line_chunk_query};
use octocode_contract_types::{LocalFetchQuery, ReadProgressUnit};
use octocode_engine::num::saturating_usize;
use octocode_tools_shared::source_view::local_fetch_query;
use octocode_tools_shared::source_view::*;

/// An offset past the end of the read's `read_total` `unit`s (lines, or the
/// bytes of its lines): nothing returned, in the shape an in-memory read
/// gives the same offset ([`past_end`]), with the file's
/// own facts.
pub(super) fn past_end_row(
    q: &LocalFetchQuery,
    streamed: &Streamed,
    unit: ReadProgressUnit,
    read_total: usize,
    len: u64,
) -> LocalFetchResult {
    let next = past_end(q);
    let offset = local_fetch_query::offset(q).unwrap_or(0);
    let (total_lines, total_bytes) = match unit {
        ReadProgressUnit::Lines => (read_total, saturating_usize(len)),
        ReadProgressUnit::Bytes => (streamed.last + 1 - streamed.first, read_total),
    };
    LocalFetchResult {
        path: local_fetch_query::path(q).to_owned(),
        source_sha256: Some(streamed.digest.clone()),
        content: Some(String::new()),
        total_lines: Some(streamed.total_lines),
        returned_bytes: Some(0),
        returned_lines: Some(0),
        pagination: Some(Pagination {
            unit,
            offset,
            length: 0,
            window: WINDOW_LINES,
            total_lines,
            total_bytes,
            has_more: false,
            next_offset: None,
            resume_line: None,
            placed: None,
            in_bytes: None,
        }),
        out_of_range: true,
        next: Some(next),
        ..LocalFetchResult::blank(ReadStatus::Success)
    }
}

/// Map a window's positions, totals and digest back to the whole file.
pub(super) fn map_to_file(result: &mut LocalFetchResult, streamed: &Streamed) {
    let shift = streamed.first - 1;
    for range in &mut result.source_line_ranges {
        range.start += shift;
        range.end += shift;
    }
    if let Some(line) = &mut result.continues_line {
        *line += shift;
    }
    result.start_line = result.source_line_ranges.first().map(|range| range.start);
    result.end_line = result.source_line_ranges.last().map(|range| range.end);
    let total = streamed.total_lines;
    result.total_lines = Some(total);
    result.source_sha256 = Some(streamed.digest.clone());
    // The note stands on the page that shows the key lines' placeholders,
    // counting those it shows: a page of the window's other lines shows none.
    let placeholder = octocode_runtime_base::security::key_fragment_placeholder();
    let shown = result.content.as_deref().map_or(0, |content| {
        content
            .lines()
            .filter(|line| line.contains(&placeholder))
            .count()
    });
    if streamed.key_lines > 0 && shown > 0 {
        result
            .warnings
            .push(octocode_runtime_base::security::redacted_mark());
    }
}

/// Add a joined part's `warning` to the row's `warnings`, once.
pub(super) fn join_warning(warnings: &mut Vec<String>, warning: String) {
    if !warnings.contains(&warning) {
        warnings.push(warning);
    }
}

/// The read's next page. A line page continues the read itself at
/// `next_offset` (counted in the read's own lines: the file's for a
/// `chunked` read, the range's otherwise), so the next window starts where
/// the page ended and the offset never resets at a window boundary. A byte
/// page continues in the bytes the read selects (the range's from its first
/// line, the file's for a chunk), as an in-memory read's does, when the pass
/// placed its window in them (`selection`); else in the bytes of the lines
/// its window was cut from.
pub(super) fn continue_window(
    q: &LocalFetchQuery,
    result: &mut LocalFetchResult,
    (streamed, selection): (&Streamed, Selection),
    span: WindowSpan,
    next_offset: Option<usize>,
) -> Result<(), String> {
    let chunked = span.chunked;
    let snapshot = streamed.digest.as_str();
    let inner = result
        .next
        .as_mut()
        .and_then(|next| next.continue_window.as_mut());
    if let Some(inner) = inner
        && local_fetch_query::unit(&inner.query) == ReadProgressUnit::Bytes
    {
        local_fetch_query::set_path(&mut inner.query, local_fetch_query::path(q))
            .map_err(|error| error.to_string())?;
        // The byte pages run to the read's last line (the file's for a chunk,
        // the range's otherwise), not the window's: the line walk they hand
        // back to goes on to that line. They count from the read's first line
        // (the file's for a chunk), the window's offset moved by the bytes of
        // the lines before the window.
        let read_last = if chunked {
            streamed.total_lines
        } else {
            span.requested_last.min(streamed.total_lines)
        };
        let read_first = if chunked { 1 } else { span.origin };
        let before = selection
            .start
            .zip(streamed.file.at)
            .and_then(|(start, at)| at.checked_sub(start));
        let offset = local_fetch_query::offset(&inner.query).unwrap_or(0);
        let (first, offset) = match before {
            Some(before) => (read_first, offset + before),
            None => (span.first, offset),
        };
        local_fetch_query::set_line_span(&mut inner.query, first, read_last)
            .map_err(|error| error.to_string())?;
        local_fetch_query::set_progress(
            &mut inner.query,
            Some(octocode_contract_types::ReadProgress {
                unit: ReadProgressUnit::Bytes,
                offset: wire_count(offset),
            }),
        );
        local_fetch_query::set_snapshot(&mut inner.query, Some(snapshot))
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    let read = next_offset
        .map(|offset| {
            let mut query = if chunked {
                line_chunk_query(q, offset).map_err(|error| error.to_string())?
            } else {
                q.clone()
            };
            local_fetch_query::set_progress(
                &mut query,
                Some(octocode_contract_types::ReadProgress {
                    unit: ReadProgressUnit::Lines,
                    offset: wire_count(offset),
                }),
            );
            local_fetch_query::set_snapshot(&mut query, Some(snapshot))
                .map_err(|error| error.to_string())?;
            Ok::<_, String>(FetchCall::page(query))
        })
        .transpose()?;
    match (result.next.as_mut(), read) {
        (Some(next), read) => next.continue_window = read,
        (None, Some(read)) => {
            result.next = Some(NextCalls {
                continue_window: Some(read),
                ..NextCalls::default()
            });
        }
        (None, None) => {}
    }
    Ok(())
}

/// A page of a read that pages a line in bytes, stated in the bytes the read
/// selects as it serves them (`selection`: the whole file for a chunk), as an
/// in-memory read states every page of such a read: a byte page at its place
/// among them, a line page (file lines `served`) as the bytes of its lines.
/// Every window and continuation of the read then counts in one coordinate,
/// under the selection's one total. Only the stated window changes: the
/// page's continuation keeps its own offsets.
pub(super) fn state_in_selection(
    result: &mut LocalFetchResult,
    streamed: &Streamed,
    served: (usize, usize),
    selection: Selection,
) {
    let (Some(at), Some(start), Some(end)) = (streamed.file.at, selection.start, selection.end)
    else {
        return;
    };
    let (Some(total), false) = (end.checked_sub(start), result.out_of_range) else {
        return;
    };
    let Some(page) = result.pagination.as_mut() else {
        return;
    };
    match page.unit {
        // Its offset counts from the window's requested lines' first byte.
        ReadProgressUnit::Bytes => {
            page.placed = (at + page.offset)
                .checked_sub(start)
                .map(|offset| (offset, total));
        }
        ReadProgressUnit::Lines => {
            // The window holds its lines from its first byte on.
            let window = streamed.window.as_slice();
            let Some(first) = served
                .0
                .checked_sub(streamed.first)
                .and_then(|lines| advance_lines(window, 0, lines))
            else {
                return;
            };
            let last = advance_lines(window, first, (served.1 + 1).saturating_sub(served.0))
                .unwrap_or(window.len());
            let Some(offset) = (at + streamed.origin.base + first).checked_sub(start) else {
                return;
            };
            page.in_bytes = Some(octocode_tools_shared::source_view::types::ByteWindow {
                offset,
                length: last - first,
                total,
            });
        }
    }
}

/// The byte of `window` where the line `count` lines after the one starting
/// at `at` starts (its length after its last line), or `None` past that.
fn advance_lines(window: &[u8], mut at: usize, count: usize) -> Option<usize> {
    for _ in 0..count {
        let rest = window.get(at..).filter(|rest| !rest.is_empty())?;
        at = memchr::memchr(b'\n', rest).map_or(window.len(), |end| at + end + 1);
    }
    Some(at)
}

/// The first and last file lines a page served.
pub(super) fn served_span(result: &LocalFetchResult) -> Option<(usize, usize)> {
    result
        .source_line_ranges
        .first()
        .map(|range| range.start)
        .zip(result.source_line_ranges.last().map(|range| range.end))
        .or(result.start_line.zip(result.end_line))
}
