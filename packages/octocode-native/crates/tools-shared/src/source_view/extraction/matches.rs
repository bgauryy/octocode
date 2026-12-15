//! `matchString` reads: each hit's context window, grown to a small
//! declaration or narrowed to bytes around long lines.
use super::super::types::{ExtractionError, LineRange, NextCalls, RegexSpans, local_fetch_query};
use super::search_lead::match_limit_lead;
use super::spans::{hit_lines, match_spans, span_budget};
use super::{Extraction, LineOffsets, merge_ranges, placed_windows_text};
use octocode_contract_types::{ErrorCode, LocalFetchQuery};

/// A requested line range and the byte span it covers.
type Region = (LineRange, (usize, usize));

/// Each requested range clamped to the file, with its byte span in
/// `lines`' source: where a region grep counts hits.
fn region_bytes(lines: &LineOffsets, ranges: &[LineRange]) -> Vec<Region> {
    ranges
        .iter()
        .filter(|range| range.start <= lines.len())
        .map(|range| {
            let end = range.end.min(lines.len());
            (
                LineRange {
                    start: range.start,
                    end,
                },
                (lines.start(range.start - 1), lines.start(end)),
            )
        })
        .collect()
}

/// The requested ranges' byte spans, with `spans` kept to the hits inside
/// them: with `ranges`, only those hits count, and their windows stay inside
/// the range that holds them. A range past the file end is invalid input.
fn ranged_spans(
    q: &LocalFetchQuery,
    lines: &LineOffsets,
    spans: &mut Vec<(usize, usize)>,
) -> Result<Vec<Region>, ExtractionError> {
    let regions = region_bytes(lines, &local_fetch_query::line_ranges(q));
    if local_fetch_query::has_ranges(q) {
        if regions.is_empty() {
            return Err(ExtractionError::new(
                ErrorCode::InvalidInput,
                format!(
                    "Requested lines start past the file end ({})",
                    octocode_engine::text::counted(lines.len(), "line", "lines")
                ),
            ));
        }
        spans.retain(|span| in_regions(&regions, *span));
    }
    Ok(regions)
}

/// Whether the span lies inside one of `regions`.
fn in_regions(regions: &[Region], (start, end): (usize, usize)) -> bool {
    regions
        .iter()
        .any(|(_, (from, to))| (*from..*to).contains(&start) && end <= *to)
}

/// Requested context stays inside the selected source ranges.
fn context_windows(
    q: &LocalFetchQuery,
    lines: &LineOffsets,
    hits: &[usize],
    regions: &[Region],
) -> Vec<LineRange> {
    let context = local_fetch_query::context_lines(q);
    hits.iter()
        .map(|&line| {
            let window = LineRange {
                start: line
                    .saturating_sub(octocode_engine::num::saturating_usize(context.before))
                    .max(1),
                end: line
                    .saturating_add(octocode_engine::num::saturating_usize(context.after))
                    .min(lines.len()),
            };
            // All ranges containing this hit intersect at the hit. Their
            // union is contiguous, so clip once without crossing a gap or
            // borrowing context from a range that did not contain it.
            if window.start == window.end || regions.is_empty() {
                return window;
            }
            let mut containing = regions
                .iter()
                .map(|(range, _)| range)
                .filter(|range| (range.start..=range.end).contains(&line));
            let Some(first) = containing.next() else {
                return window;
            };
            let (mut start, mut end) = (first.start, first.end);
            while start > window.start || end < window.end {
                let Some(range) = containing.next() else {
                    break;
                };
                start = start.min(range.start);
                end = end.max(range.end);
            }
            LineRange {
                start: window.start.max(start),
                end: window.end.min(end),
            }
        })
        .collect()
}

pub(super) fn match_extract(
    q: &LocalFetchQuery,
    (content, written): (&str, &[std::ops::Range<usize>]),
    lines: &LineOffsets,
    patterns: &[&str],
) -> Result<Extraction, ExtractionError> {
    let RegexSpans {
        mut spans,
        truncated,
        held: _spans_held,
        missed,
    } = match_spans(q, content, written, patterns)?;
    let regions = ranged_spans(q, lines, &mut spans)?;
    let hits = hit_lines(lines, &spans);
    // The last line the capped scan reached: matches after it went unseen.
    let limit_line = truncated.then(|| hits.last().copied()).flatten();
    if hits.is_empty() {
        let mut next = NextCalls::default();
        let mut warnings = vec![];
        if truncated {
            warnings.push(match_limit_warning(None));
            next.text_search = match_limit_lead(q, patterns);
        }
        return Ok(Extraction {
            text: String::new(),
            source_lines: Some(vec![]),
            start: None,
            end: None,
            match_ranges: vec![],
            matched_lines: vec![],
            count: Some(0),
            warnings,
            clips: vec![],
            next,
            blocks: vec![],
            match_limited: truncated,
            match_windows: vec![],
            unmatched: vec![],
        });
    }
    let unmatched = unmatched_terms(q, (content, written), patterns, (&missed, &regions))?;
    let mut warnings = vec![];
    let mut windows = context_windows(q, lines, &hits, &regions);
    let mut blocks = vec![];
    let mut next = NextCalls::default();
    if !local_fetch_query::block(q) {
        let left_out = clip_long_context(lines, &hits, &mut windows);
        if let Some(note) = long_context_note(lines, &left_out) {
            warnings.push(note);
            next.read = super::super::types::line_read(q, &left_out)
                .map(super::super::types::FetchCall::needed);
        }
    }
    let windows = if local_fetch_query::block(q) {
        super::super::block::widen_matches(
            content,
            local_fetch_query::path(q),
            &hits,
            windows,
            &mut warnings,
            &mut blocks,
            &mut next,
        )
    } else {
        windows
    };
    let ranges = merge_ranges(windows);
    let (text, selected, placed) = placed_windows_text(content, lines, &ranges);
    let match_windows = long_line_windows(content, lines, &spans, (&ranges, &placed));
    if let Some(line) = limit_line {
        warnings.push(match_limit_warning(Some(line)));
        next.text_search = match_limit_lead(q, patterns);
    }
    Ok(Extraction {
        text,
        source_lines: Some(selected),
        start: ranges.first().map(|r| r.start),
        end: ranges.last().map(|r| r.end),
        match_ranges: ranges,
        // Every match, however many share a line (a minified line holds many).
        count: Some(spans.len()),
        matched_lines: hits,
        warnings,
        clips: vec![],
        next,
        blocks,
        match_limited: limit_line.is_some(),
        match_windows,
        unmatched,
    })
}

/// Each hit's context window stopped before its nearest context line too
/// long to show whole ([`FITS_ANY_BYTE_PAGE`], the length past which a hit
/// line itself shows only bytes around its match): such a line would fill
/// the read's pages ahead of the hit. Returns the context lines left out,
/// as sorted disjoint ranges.
fn clip_long_context(
    lines: &LineOffsets,
    hits: &[usize],
    windows: &mut [LineRange],
) -> Vec<LineRange> {
    let long = |line: usize| lines.start(line) - lines.start(line - 1) > FITS_ANY_BYTE_PAGE;
    let mut left_out = Vec::new();
    for (&hit, window) in hits.iter().zip(windows.iter_mut()) {
        if let Some(edge) = (window.start..hit).rev().find(|&line| long(line)) {
            left_out.push(LineRange {
                start: window.start,
                end: edge,
            });
            window.start = edge + 1;
        }
        if let Some(edge) = (hit + 1..=window.end).find(|&line| long(line)) {
            left_out.push(LineRange {
                start: edge,
                end: window.end,
            });
            window.end = edge - 1;
        }
    }
    // A line another hit's window shows is not left out.
    let shown = merge_ranges(windows.to_vec());
    let mut out: Vec<LineRange> = Vec::new();
    for range in merge_ranges(left_out) {
        let mut line = range.start;
        while line <= range.end {
            let at = shown.partition_point(|window| window.end < line);
            match shown.get(at).filter(|window| window.start <= line) {
                Some(window) => line = window.end + 1,
                None => {
                    let end = shown
                        .get(at)
                        .map_or(range.end, |window| range.end.min(window.start - 1));
                    out.push(LineRange { start: line, end });
                    line = end + 1;
                }
            }
        }
    }
    out
}

/// The warning of context lines [`clip_long_context`] left out, naming the
/// long ones and the read that returns them all.
fn long_context_note(lines: &LineOffsets, left_out: &[LineRange]) -> Option<String> {
    let long: Vec<String> = left_out
        .iter()
        .flat_map(|range| range.start..=range.end)
        .filter_map(|line| {
            let bytes = lines.start(line) - lines.start(line - 1);
            (bytes > FITS_ANY_BYTE_PAGE).then(|| format!("{line} ({bytes} bytes)"))
        })
        .collect();
    let spans: Vec<String> = left_out
        .iter()
        .map(|range| {
            if range.start == range.end {
                range.start.to_string()
            } else {
                format!("{}-{}", range.start, range.end)
            }
        })
        .collect();
    (!left_out.is_empty()).then(|| {
        format!(
            "contextLines: line {} too long to show whole, so each hit's window stops before it; context left out: lines {}, which the related read returns.",
            long.join(", "),
            spans.join(", ")
        )
    })
}

/// The entries of a list `matchString` that select no hit, as written:
/// those whose scan of the file found none (`missed`), and, in a `ranges`
/// read, those whose every match lies outside the requested `regions`.
fn unmatched_terms(
    q: &LocalFetchQuery,
    (content, written): (&str, &[std::ops::Range<usize>]),
    patterns: &[&str],
    (missed, regions): (&[usize], &[Region]),
) -> Result<Vec<String>, ExtractionError> {
    if patterns.len() < 2 {
        return Ok(vec![]);
    }
    let mut unmatched = Vec::new();
    for (index, pattern) in patterns.iter().enumerate() {
        let selects = if missed.contains(&index) {
            false
        } else if local_fetch_query::has_ranges(q) {
            match_spans(q, content, written, std::slice::from_ref(pattern))?
                .spans
                .iter()
                .any(|span| in_regions(regions, *span))
        } else {
            true
        };
        if !selects {
            unmatched.push((*pattern).to_owned());
        }
    }
    Ok(unmatched)
}

/// Bytes shown on each side of a match in a line too long for a byte page:
/// the context of a hit whose line cannot be its context. A search row of
/// such a line shows the same.
pub const MATCH_MARGIN: usize = 80;

/// Bytes a line holds at most to show whole in a match read, whatever its
/// characters: a long line's ([`super::super::pagination::MIN_BYTE_PAGE`])
/// room over the widest escape. A narrower page reads such a line by bytes.
pub const FITS_ANY_BYTE_PAGE: usize = super::super::pagination::MIN_BYTE_PAGE / 6;

/// The bytes of the view around each match in a line longer than
/// [`FITS_ANY_BYTE_PAGE`]: [`MATCH_MARGIN`] on each side, inside the line,
/// every edge a clean cut, overlapping and touching windows merged. `shown`
/// is the view's line ranges with the view byte each starts at. The page
/// cutter decides which of these lines outgrow its byte page; their byte
/// walks show these windows first.
fn long_line_windows(
    content: &str,
    lines: &LineOffsets,
    spans: &[(usize, usize)],
    shown: (&[LineRange], &[usize]),
) -> Vec<(usize, usize)> {
    // Each window as asked, inside its line; spans come in source order, so
    // the windows of one line mostly merge as they arrive.
    let mut asked: Vec<(usize, usize)> = vec![];
    for &(start, end) in spans {
        let last = lines.line_at(end.max(start + 1) - 1);
        for line in lines.line_at(start)..=last {
            let (line_start, line_end) = (lines.start(line), lines.start(line + 1));
            if line_end - line_start <= FITS_ANY_BYTE_PAGE {
                continue;
            }
            let from = start.saturating_sub(MATCH_MARGIN).max(line_start);
            let to = end.saturating_add(MATCH_MARGIN).min(line_end);
            match asked.last_mut() {
                Some(before) if before.0 >= line_start && before.0 <= from && from <= before.1 => {
                    before.1 = before.1.max(to);
                }
                _ => asked.push((from, to)),
            }
        }
    }
    asked.sort_unstable();
    // Clean edges, in order: each scan for a marker looks back no further
    // than the clean cut before it, so a line is read once however many
    // windows it holds.
    let mut line = 0..0;
    let mut cut: Vec<(usize, usize)> = vec![];
    for (from, to) in asked {
        if !line.contains(&from) {
            let at = lines.line_at(from);
            line = lines.start(at)..lines.start(at + 1);
        }
        match cut.last_mut().filter(|before| before.0 >= line.start) {
            Some(before) if from <= before.1 => {
                before.1 = octocode_runtime_base::response::cut::clean_cut_past(
                    content,
                    before.1,
                    to.max(before.1),
                );
            }
            before => {
                let floor = before.map_or(line.start, |before| before.1);
                let start =
                    octocode_runtime_base::response::cut::clean_cut_from(content, floor, from);
                cut.push((
                    start,
                    octocode_runtime_base::response::cut::clean_cut_past(content, start, to),
                ));
            }
        }
    }
    // Each window's place in the view: its line range's, plus its bytes
    // into that range.
    let (ranges, placed) = shown;
    cut.into_iter()
        .filter_map(|(start, end)| {
            let line = lines.line_at(start) + 1;
            let at = ranges.partition_point(|range| range.end < line);
            let range = ranges.get(at).filter(|range| range.start <= line)?;
            let view = placed.get(at)? + start - lines.start(range.start - 1);
            Some((view, view + end - start))
        })
        .collect()
}

/// The warning of a scan the memory budget stopped, after the last match it
/// held on `line` (none: before the first).
fn match_limit_warning(line: Option<usize>) -> String {
    let at = line.map_or_else(
        || "before its first match".to_owned(),
        |line| format!("at line {line}"),
    );
    format!(
        "Regex match limit: the scan stopped {at} because the process memory budget ({} bytes) has no room for more match spans; matches after it are not selected; narrow the regex to select them.",
        span_budget().limit()
    )
}
