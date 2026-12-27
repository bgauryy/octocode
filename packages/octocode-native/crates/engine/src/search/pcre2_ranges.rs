//! PCRE2 match ranges in one in-memory text (a file read's `regexEngine:"pcre2"`),
//! run inline under native PCRE2 execution limits (`match_limit`, `depth_limit`,
//! `heap_limit`, bounded JIT stack) and optional lock-free callout cancellation.
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64};

use super::pcre2_native::{CalloutBudget, CancelProbe, Pcre2Error, Pcre2ErrorKind};
use super::span_sink::{CappedSpans, SpanSink};
use super::text_search::pcre2_builder;
use crate::types::PatternSyntax;

/// Cumulative PCRE2 callout budget across an entire range scan (multiple
/// `pcre2_match_8` calls in `find_iter` or `written::each_own_in`). Generous
/// for multi-megabyte files with normal regexes while stopping multi-match
/// backtracking patterns that stay below the per-call `PCRE2_MATCH_LIMIT`.
const PCRE2_RANGE_SCAN_CALLOUT_BUDGET: u64 = 10_000_000;

/// Why a PCRE2 range scan returned no ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pcre2RangesError {
    /// The pattern does not compile.
    InvalidPattern(String),
    /// The pattern compiles but costs too much on this text: it hit PCRE2's
    /// native matching, depth, heap, or JIT stack limit. Another pattern or
    /// the Rust engine answers.
    PatternLimit(String),
    /// The scan could not run or was cancelled by the caller.
    Unavailable(String),
}

/// Byte ranges `[start, end)` of up to `max_matches` matches of `pattern` in
/// `input`, in order. `^`/`$` anchor per line; matches may span lines.
pub fn pcre2_find_ranges(
    pattern: &str,
    case_insensitive: bool,
    input: &str,
    max_matches: usize,
) -> Result<Vec<(usize, usize)>, Pcre2RangesError> {
    pcre2_scan_ranges(
        pattern,
        case_insensitive,
        input,
        &[],
        CappedSpans::new(max_matches),
    )
    .map(CappedSpans::into_spans)
}

/// Offer every match of `pattern` in `input` to `sink`, in order, until it
/// stops the scan; the sink comes back with what it kept. `written` are the
/// byte ranges of `input` a redaction wrote: a match their own spelling makes
/// is none ([`super::text_search::written::each_own_in`]).
pub fn pcre2_scan_ranges<S: SpanSink>(
    pattern: &str,
    case_insensitive: bool,
    input: &str,
    written: &[Range<usize>],
    sink: S,
) -> Result<S, Pcre2RangesError> {
    scan_ranges_with_probe(
        pattern,
        case_insensitive,
        (input, written),
        sink,
        CancelProbe::default(),
    )
}

/// [`pcre2_scan_ranges`] with a lock-free cancellation callback polled inside
/// PCRE2's auto-callout so long matches abort inline without spawning threads.
pub fn pcre2_scan_ranges_cancellable<S: SpanSink>(
    pattern: &str,
    case_insensitive: bool,
    input: &str,
    written: &[Range<usize>],
    sink: S,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<S, Pcre2RangesError> {
    scan_ranges_with_probe(
        pattern,
        case_insensitive,
        (input, written),
        sink,
        CancelProbe {
            cancelled: Some(cancelled),
            ..CancelProbe::default()
        },
    )
}

fn map_match_error(error: Pcre2Error) -> Pcre2RangesError {
    match error.kind() {
        Pcre2ErrorKind::Compile => Pcre2RangesError::InvalidPattern(error.to_string()),
        Pcre2ErrorKind::Cancelled | Pcre2ErrorKind::Allocation => {
            Pcre2RangesError::Unavailable(error.to_string())
        }
        Pcre2ErrorKind::Limit
        | Pcre2ErrorKind::Match
        | Pcre2ErrorKind::Option
        | Pcre2ErrorKind::Info => Pcre2RangesError::PatternLimit(format!(
            "{error}; simplify the pattern or use {}",
            PatternSyntax::Regex.as_query()
        )),
    }
}

fn scan_ranges_with_probe<S: SpanSink>(
    pattern: &str,
    case_insensitive: bool,
    (input, written): (&str, &[Range<usize>]),
    mut sink: S,
    probe: CancelProbe<'_>,
) -> Result<S, Pcre2RangesError> {
    let mut builder = pcre2_builder();
    builder
        .caseless(case_insensitive)
        .multi_line(true)
        .crlf(true);
    let matcher = builder.build(pattern).map_err(map_match_error)?;

    let budget_used = AtomicU64::new(0);
    let budget_exceeded = AtomicBool::new(false);
    let probe = CancelProbe {
        callout_budget: Some(CalloutBudget {
            used: &budget_used,
            limit: PCRE2_RANGE_SCAN_CALLOUT_BUDGET,
            exceeded: &budget_exceeded,
        }),
        ..probe
    };

    let scanned: Result<(), Pcre2Error> = if written.is_empty() {
        matcher
            .try_find_iter_at_with_cancel(input.as_bytes(), 0, probe, |found| {
                Ok::<bool, std::convert::Infallible>(sink.accept((found.start(), found.end())))
            })
            .map(|inner| match inner {
                Ok(()) => {}
            })
    } else {
        super::text_search::written::each_own_in(
            input,
            written,
            |text: &str, at| {
                Ok(matcher
                    .find_at_with_cancel(text.as_bytes(), at, probe)?
                    .map(|m| m.start()..m.end()))
            },
            |found| sink.accept((found.start, found.end)),
        )
    };
    scanned.map(|()| sink).map_err(map_match_error)
}

#[cfg(test)]
mod tests;
