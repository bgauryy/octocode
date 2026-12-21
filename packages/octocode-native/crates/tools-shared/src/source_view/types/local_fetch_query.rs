//! Typed views of the exact generated reader alternatives.
use super::LineRange;
use crate::variant_field::variant_field;
use octocode_contract_types::{
    CaseMode, LocalFetchQuery, LocalFetchQueryContent0, LocalFetchQueryContentRanges,
    LocalFetchQuerySymbols, LocalFetchQuerySymbolsView, ReadProgress, ReadProgressUnit, ReadView,
    RegexEngine, SourceLineRange,
};
use octocode_engine::num::saturating_usize;
use octocode_runtime_base::num::usize_of_signed;
use serde_json::{Value, json};

/// Binds `$q` to the query struct of every view.
macro_rules! each_shape {
    ($query:expr, $q:ident => $body:expr) => {
        variant_field!($query, each [
            LocalFetchQuery::Content0, LocalFetchQuery::ContentRanges,
            LocalFetchQuery::ContentMatchString, LocalFetchQuery::Compact3,
            LocalFetchQuery::CompactRanges, LocalFetchQuery::CompactMatchString,
            LocalFetchQuery::Auto6, LocalFetchQuery::AutoRanges, LocalFetchQuery::AutoMatchString,
            LocalFetchQuery::Symbols,
        ] $q => $body)
    };
}

/// Binds `$q` to the query struct of a view with `ranges`; `$other` answers
/// for the rest.
macro_rules! ranged_view {
    ($query:expr, $q:ident => $body:expr, else => $other:expr) => {
        variant_field!($query, each [
            LocalFetchQuery::ContentRanges, LocalFetchQuery::ContentMatchString,
            LocalFetchQuery::CompactRanges, LocalFetchQuery::CompactMatchString,
            LocalFetchQuery::AutoRanges, LocalFetchQuery::AutoMatchString,
        ] $q => $body, else => $other)
    };
}

/// Binds `$q` to the query struct of a `matchString` read, in a text
/// view; `$other` answers for the rest.
macro_rules! match_view {
    ($query:expr, $q:ident => $body:expr, else => $other:expr) => {
        variant_field!($query, each [
            LocalFetchQuery::ContentMatchString, LocalFetchQuery::CompactMatchString,
            LocalFetchQuery::AutoMatchString,
        ] $q => $body, else => $other)
    };
}

pub fn path(query: &LocalFetchQuery) -> &str {
    each_shape!(query, q => q.path.as_str())
}

/// A `matchString` read's matcher: its patterns' engine and case mode.
pub(crate) fn matcher(query: &LocalFetchQuery) -> Option<(RegexEngine, CaseMode)> {
    match_view!(query, q => Some((
        q.regex_engine.unwrap_or(RegexEngine::Literal),
        q.case_mode,
    )), else => None)
}

/// Sets a `matchString` read's case mode; any other read has none.
pub(crate) fn set_case_mode(query: &mut LocalFetchQuery, mode: CaseMode) {
    match_view!(query, q => q.case_mode = mode, else => ());
}

pub(crate) fn has_matches(query: &LocalFetchQuery) -> bool {
    matcher(query).is_some()
}

pub fn is_regex(query: &LocalFetchQuery) -> bool {
    matcher(query).is_some_and(|(engine, _)| engine != RegexEngine::Literal)
}

pub(crate) fn is_pcre2(query: &LocalFetchQuery) -> bool {
    matcher(query).is_some_and(|(engine, _)| engine == RegexEngine::Pcre2)
}

pub fn case_sensitive_for(query: &LocalFetchQuery, pattern: &str) -> bool {
    matcher(query).is_some_and(|(_, mode)| match mode {
        CaseMode::Sensitive => true,
        CaseMode::Smart => pattern.chars().any(char::is_uppercase),
        CaseMode::Insensitive => false,
    })
}

/// A `matchString` read's `contextLines` as sent; `None` for any other read.
pub(crate) fn sent_context_lines(
    query: &LocalFetchQuery,
) -> Option<octocode_contract_types::ContextLines> {
    match_view!(query, q => q.context_lines.clone(), else => None)
}

/// The lines kept around each `matchString` hit: the query's `contextLines`,
/// else the contract's default (`limits.defaultReadContextLines`).
pub fn context_lines(query: &LocalFetchQuery) -> octocode_engine::types::SearchContext {
    sent_context_lines(query).as_ref().map_or_else(
        || {
            octocode_engine::types::SearchContext::symmetric(octocode_engine::num::saturating_u32(
                octocode_runtime_base::id::DEFAULT_READ_CONTEXT_LINES,
            ))
        },
        |context| octocode_engine::types::SearchContext {
            before: octocode_runtime_base::num::u32_of_signed(context.before),
            after: octocode_runtime_base::num::u32_of_signed(context.after),
        },
    )
}

pub fn match_strings(query: &LocalFetchQuery) -> Vec<&str> {
    match_view!(
        query,
        q => q.match_string.0.iter().map(|term| term.as_str()).collect(),
        else => Vec::new()
    )
}

fn ranges(query: &LocalFetchQuery) -> &[SourceLineRange] {
    ranged_view!(query, q => &q.ranges, else => &[])
}

/// The end of a range sent without `endLine`: past any file, below overflow.
/// It means "to the file's end" and is never shown: a reply names such a
/// range by its first line.
pub const OPEN_END: usize = i32::MAX as usize;

/// A requested range as a reply names it: `4-9`, or `from line 4` for one
/// sent without `endLine`.
pub fn named_range(range: &LineRange) -> String {
    if range.end == OPEN_END {
        format!("from line {}", range.start)
    } else {
        format!("{}-{}", range.start, range.end)
    }
}

pub fn line_ranges(query: &LocalFetchQuery) -> Vec<LineRange> {
    ranges(query)
        .iter()
        .map(|range| LineRange {
            start: saturating_usize(range.start_line.get()),
            // No endLine: to the end of the file; the reader clips every range there.
            end: range
                .end_line
                .map_or(OPEN_END, |end| saturating_usize(end.get())),
        })
        .collect()
}

pub fn has_ranges(query: &LocalFetchQuery) -> bool {
    !ranges(query).is_empty()
}

fn single_range(query: &LocalFetchQuery) -> Option<LineRange> {
    match line_ranges(query).as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

pub fn start_line(query: &LocalFetchQuery) -> Option<usize> {
    single_range(query).map(|range| range.start)
}

pub fn end_line(query: &LocalFetchQuery) -> Option<usize> {
    single_range(query).map(|range| range.end)
}

pub fn block(query: &LocalFetchQuery) -> bool {
    ranged_view!(query, q => q.block == Some(true), else => false)
}

/// The candidate view. Auto reads try compact only after selection.
pub fn view(query: &LocalFetchQuery) -> ReadView {
    requested_view(query).unwrap_or(ReadView::Compact)
}
/// Auto defers the choice until the redacted selection is available.
pub(crate) fn automatic(query: &LocalFetchQuery) -> bool {
    requested_view(query).is_none()
}
/// The explicit view. A content form's `view` may be left out:
/// the runtime states the minify setting's view before a read runs, so a
/// form without one is content, the form it parsed as.
pub(crate) fn requested_view(query: &LocalFetchQuery) -> Option<ReadView> {
    Some(match query {
        LocalFetchQuery::Auto6(_)
        | LocalFetchQuery::AutoRanges(_)
        | LocalFetchQuery::AutoMatchString(_) => return None,
        LocalFetchQuery::Compact3(_)
        | LocalFetchQuery::CompactRanges(_)
        | LocalFetchQuery::CompactMatchString(_) => ReadView::Compact,
        LocalFetchQuery::Symbols(_) => ReadView::Symbols,
        LocalFetchQuery::Content0(_)
        | LocalFetchQuery::ContentRanges(_)
        | LocalFetchQuery::ContentMatchString(_) => ReadView::Content,
    })
}

pub fn snapshot(query: &LocalFetchQuery) -> Option<&str> {
    each_shape!(query, q => q.snapshot.as_ref().map(|value| value.as_str()))
}

pub fn read_progress(query: &LocalFetchQuery) -> Option<&ReadProgress> {
    each_shape!(query, q => q.read_progress.as_ref())
}

pub fn offset(query: &LocalFetchQuery) -> Option<usize> {
    read_progress(query).map(|progress| usize_of_signed(progress.offset))
}

/// Lines one page holds at most: the caller's `limit`; omitted, the page
/// budget alone cuts it.
pub fn line_limit(query: &LocalFetchQuery) -> usize {
    each_shape!(query, q => q.limit.map_or(usize::MAX, |limit| saturating_usize(limit.get())))
}

pub fn unit(query: &LocalFetchQuery) -> ReadProgressUnit {
    read_progress(query).map_or(ReadProgressUnit::Lines, |progress| progress.unit)
}

pub fn set_progress(query: &mut LocalFetchQuery, progress: Option<ReadProgress>) {
    each_shape!(query, q => q.read_progress = progress);
}

/// Revalidate an internally derived selection through the generated exact alternatives.
pub fn updated(
    query: &LocalFetchQuery,
    changes: Value,
) -> Result<LocalFetchQuery, serde_json::Error> {
    let mut value = serde_json::to_value(query)?;
    if let (Some(row), Some(changes)) = (value.as_object_mut(), changes.as_object()) {
        for (key, value) in changes {
            if value.is_null() {
                row.remove(key);
            } else {
                row.insert(key.clone(), value.clone());
            }
        }
    }
    serde_json::from_value(value)
}

pub fn set_line_span(
    query: &mut LocalFetchQuery,
    start: usize,
    end: usize,
) -> Result<(), serde_json::Error> {
    set_line_spans(query, &[(start, end)])
}

pub fn set_line_spans(
    query: &mut LocalFetchQuery,
    spans: &[(usize, usize)],
) -> Result<(), serde_json::Error> {
    *query = updated(
        query,
        json!({"ranges": spans.iter().map(|(start, end)| json!({"startLine":start,"endLine":end})).collect::<Vec<_>>()}),
    )?;
    Ok(())
}

/// The file's last window a read whose every range starts past the end of
/// its `total_lines` lines repairs to: as wide as the widest range asked,
/// and no wider than `page_lines`, the last lines one page holds
/// ([`super::super::pagination::tail_page_lines`]), so an open-ended or wide
/// range reads the file's last page, never the whole file. `None` when a
/// range reaches into the file (that read is served, clamped) or the file
/// has no line.
pub fn last_window_span(
    query: &LocalFetchQuery,
    total_lines: usize,
    page_lines: usize,
) -> Option<(usize, usize)> {
    let requested = line_ranges(query);
    if total_lines == 0
        || requested.is_empty()
        || requested.iter().any(|range| range.start <= total_lines)
    {
        return None;
    }
    let width = requested
        .iter()
        .map(|range| range.end.saturating_sub(range.start) + 1)
        .max()?
        .min(page_lines.max(1));
    Some((total_lines.saturating_sub(width - 1).max(1), total_lines))
}

pub fn set_path(
    query: &mut LocalFetchQuery,
    path: &str,
) -> Result<(), octocode_contract_types::error::ConversionError> {
    each_shape!(query, q => { q.path = path.parse()?; Ok(()) })
}

pub fn set_snapshot(
    query: &mut LocalFetchQuery,
    snapshot: Option<&str>,
) -> Result<(), octocode_contract_types::error::ConversionError> {
    each_shape!(query, q => { q.snapshot = snapshot.map(str::parse).transpose()?; Ok(()) })
}

/// A whole-file read of `path`, in the view the minify setting gives an
/// omitted one: the lead that opens a file.
pub fn read_lead(path: &str) -> Option<LocalFetchQuery> {
    Some(
        LocalFetchQueryContent0 {
            limit: None,
            path: path.try_into().ok()?,
            read_progress: None,
            snapshot: None,
            view: None,
        }
        .into(),
    )
}

/// A read of `path` over the inclusive `(start, end)` line windows, in the
/// view the minify setting gives an omitted one; `None` when a window starts
/// or ends before line 1.
pub fn ranges_lead(path: &str, windows: &[(u64, u64)]) -> Option<LocalFetchQuery> {
    let ranges = windows
        .iter()
        .map(|&(start, end)| {
            Some(SourceLineRange {
                start_line: std::num::NonZeroU64::new(start)?,
                end_line: Some(std::num::NonZeroU64::new(end)?),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(
        LocalFetchQueryContentRanges {
            block: None,
            limit: None,
            path: path.try_into().ok()?,
            ranges,
            read_progress: None,
            snapshot: None,
            view: None,
        }
        .into(),
    )
}

/// The `symbols` outline of `path`.
pub fn outline_lead(path: &str) -> Option<LocalFetchQuery> {
    Some(
        LocalFetchQuerySymbols {
            limit: None,
            path: path.try_into().ok()?,
            read_progress: None,
            snapshot: None,
            view: LocalFetchQuerySymbolsView::Symbols,
        }
        .into(),
    )
}

/// Whether a file named `path` may have a `symbols` outline, by its name
/// alone: a language a grammar outlines, or a document (Markdown headings,
/// JSON, YAML or TOML keys). Any other file has none whatever it holds.
pub fn may_outline(path: &str) -> bool {
    let extension = octocode_engine::text::extension_of(path, true, "");
    octocode_syntax::signatures::languages::find_entry(&extension).is_some()
        || octocode_runtime_base::content::DocumentFormat::of(path).is_some()
}

/// The read that opens the file `path` when nothing of it is selected yet:
/// its outline where it may have one ([`may_outline`]), else its content,
/// so the lead never asks for a view the file cannot give.
pub fn open_lead(path: &str) -> Option<LocalFetchQuery> {
    if may_outline(path) {
        outline_lead(path)
    } else {
        read_lead(path)
    }
}
