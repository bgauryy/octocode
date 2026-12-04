//! The view pipeline: one fetched source, one localFetch query, one result.
//! Local and remote reads use the same request-owned pipeline; source acquisition
//! stays with the caller.
#[cfg(test)]
use super::extraction::extract;
use super::types::*;
use super::{no_match::*, prepare::*};
use octocode_contract_types::{ErrorCode, LocalFetchQuery, ReadView};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::security::scan::ContentScan;

mod compact;
mod page;
mod select;
mod warnings;

use page::{cut_page, page_result};
use select::{Minified, Refused, select_view};

/// Shared post-acquisition content processing. Callers own source authorization,
/// binary/transport limits and provenance.
pub fn process_fetched_content(
    q: &LocalFetchQuery,
    bytes: &[u8],
    source_path: &std::path::Path,
    facts: &SourceFacts,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let provider_path = source_path.file_name().map_or_else(
        || ".".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    process_fetched_content_as(
        q,
        bytes,
        source_path,
        &provider_path,
        facts,
        security,
        cancel,
    )
}

/// [`process_fetched_content`] of a source the provider names `provider_path`
/// (the path a redaction scan judges the text as).
pub fn process_fetched_content_as<S: ContentScan>(
    q: &LocalFetchQuery,
    bytes: &[u8],
    source_path: &std::path::Path,
    provider_path: &str,
    facts: &SourceFacts,
    security: &S,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let sha256 = octocode_engine::digest::sha256(bytes);
    // A continuation page of these bytes replays the view its cursor's
    // first page built, and only cuts its own page from it.
    let retention =
        super::retained::Retention::of(q, &sha256, (source_path, provider_path), facts, security);
    if let Some(kept) = retention.as_ref().and_then(|kept| kept.replay(q)) {
        let page = Page {
            source: &kept.source,
            ext: &kept.ext,
            view: &kept.view,
        };
        return render(q, page, facts, source_path, cancel);
    }
    // A range or match read of bytes already scanned at this path reuses that
    // scan; a cancelled row still ends in `prepare_source`.
    let scan = super::retained::ScannedSource::of(
        q,
        &sha256,
        (source_path, provider_path),
        facts,
        security,
    );
    let scanned = scan.as_ref().and_then(|scan| scan.get(q));
    let had_offsets = scanned
        .as_deref()
        .is_some_and(|cached| cached.offsets.is_some());
    let mut source = match scanned.as_deref() {
        Some(scanned) if cancel.check().is_ok() => scanned.shared(),
        _ => match prepare_source(q, bytes, sha256, facts, source_path, security, cancel) {
            Ok(source) => source,
            Err(result) => return *result,
        },
    };
    // A whole-text read moves the source into its view instead of copying
    // it: nothing after the extraction reads the source text of such a read.
    let extracted = if super::extraction::selects_whole(q) {
        if scanned.is_none()
            && let Some(scan) = scan
        {
            scan.keep(&source);
        }
        Ok(super::extraction::Extraction::whole(
            std::mem::take(&mut source.text).into_owned(),
        ))
    } else {
        // A pattern or range read reuses the offsets its preparation built,
        // and keeps them: its byte pages are placed in the source by them.
        let offsets = source
            .offsets
            .get_or_insert_with(|| {
                std::sync::Arc::new(super::extraction::LineOffsets::new(&source.text))
            })
            .clone();
        if (scanned.is_none() || !had_offsets)
            && let Some(scan) = scan
        {
            scan.keep(&source);
        }
        super::extraction::extract_indexed(q, &source.text, &source.written(), &offsets)
    };
    let mut ext = match extracted {
        Ok(extraction) => extraction,
        Err(error) => return extraction_error(q, error, source.total_lines),
    };
    if ext.count == Some(0) {
        // A misremembered declaration head reads the file's one declaration
        // of its name, as that read of the declaration's own line.
        if let Some((declared, warning)) = declared_read(q, &source.text, &source.written()) {
            let mut read = process_fetched_content_as(
                &declared,
                bytes,
                source_path,
                provider_path,
                facts,
                security,
                cancel,
            );
            read.warnings.insert(0, warning);
            return read;
        }
        let mut missed = no_match(q, &source);
        if ext.match_limited {
            disclose_match_limit(&mut missed, ext);
        }
        return missed;
    }
    let view = match select_view(q, &mut ext, &source.text, cancel) {
        Ok(view) => view,
        Err(Refused::Minified(minified)) => {
            return minified_text(q, minified, source.total_lines);
        }
    };
    let page = Page {
        source: &source,
        ext: &ext,
        view: &view,
    };
    let result = render(q, page, facts, source_path, cancel);
    if let Some(retention) = retention {
        retention.keep(&result, source, ext, view);
    }
    result
}

/// The view a page is cut from.
struct Page<'a> {
    source: &'a Source<'a>,
    ext: &'a super::extraction::Extraction,
    view: &'a View,
}

/// Cut this page from its view and build its row.
fn render(
    q: &LocalFetchQuery,
    page: Page<'_>,
    facts: &SourceFacts,
    source_path: &std::path::Path,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let Page { source, ext, view } = page;
    if let Err(e) = cancel.check() {
        return LocalFetchResult::error(
            local_fetch_query::path(q).to_owned(),
            ErrorCode::Cancelled,
            e,
        );
    }
    // The row's share of the response window, which the whole row (and
    // what the caller adds beside it) fits; a tiny window still keeps half
    // of itself, as page budgets do.
    let own = SourceFacts {
        window: facts
            .window
            .map(|window| window.saturating_sub(facts.beside).max(window / 2).max(1)),
        beside: 0,
        ..facts.clone()
    };
    let facts = &own;
    // The first cut takes the row's whole share; a row wider than its share
    // as published is cut again to the share less its measured skeleton,
    // until it fits or holds one line. Each cut is a complete page with its
    // own continuation, so a shorter one loses nothing.
    let mut fill = None;
    // What the read's first page leads with when it does not hold the whole
    // view, decided on its first cut that overflows (`None`: not yet).
    let mut lead: Option<Option<Lead>> = None;
    loop {
        let cut = match cut_page(q, view, ext, source, facts, fill) {
            Ok(cut) => cut,
            Err(result) => return *result,
        };
        if let Err(e) = cancel.check() {
            return LocalFetchResult::error(
                local_fetch_query::path(&cut.q).to_owned(),
                ErrorCode::Cancelled,
                e,
            );
        }
        let counted = cut.counted;
        let mut result = page_result(cut, source, ext, view, source_path, facts);
        if lead.is_none() && overflows(&result) {
            lead = Some(Lead::of(q, view, ext, source, facts));
        }
        if let Some(Some(lead)) = &lead {
            lead.lead(&mut result);
        }
        match facts
            .window
            .and_then(|share| refit(&result, counted, share))
        {
            Some(less) => fill = Some(less),
            None => return result,
        }
    }
}

/// The first page of a line read that does not hold the whole view.
fn overflows(result: &LocalFetchResult) -> bool {
    result.status == ReadStatus::Success
        && result.pagination.as_ref().is_some_and(|page| {
            page.unit == octocode_contract_types::ReadProgressUnit::Lines
                && page.offset == 0
                && page.has_more
        })
}

/// What the first page of a read over its page leads with
/// ([`octocode_runtime_base::response::numbered::OUTLINE`]): a whole read,
/// the file's outline as `view:"symbols"` gives it; a `matchString` read,
/// every hit. The page's lines still page as before and its continuation
/// reads on from them, so the walk reads every line once.
struct Lead {
    text: String,
    /// What the page states beside it: an outline's recovered-parse note, a
    /// read of several patterns' hits per pattern.
    notes: Vec<String>,
}

impl Lead {
    /// The lead of a first page cut from a whole view (no `readProgress`, no
    /// streamed window) of the exact text.
    fn of(
        q: &LocalFetchQuery,
        view: &View,
        ext: &super::extraction::Extraction,
        source: &Source<'_>,
        facts: &SourceFacts,
    ) -> Option<Self> {
        if local_fetch_query::read_progress(q).is_some()
            || view.mode.is_some()
            || facts.byte_origin.is_some()
            || facts.file_lines.is_some()
        {
            return None;
        }
        match q {
            LocalFetchQuery::Content0(asked) if asked.view.is_none() && asked.limit.is_none() => {
                Self::overview(&view.text, local_fetch_query::path(q))
            }
            LocalFetchQuery::ContentMatchString(_) if ext.match_windows.is_empty() => {
                Self::hits(q, ext, source)
            }
            _ => None,
        }
    }

    /// The outline of a whole file's declarations, or of a Markdown file's
    /// headings, when smaller than the file: plain text and data have none.
    fn overview(text: &str, path: &str) -> Option<Self> {
        let symbols = super::outline::declared_outline(text, path).ok()?;
        let outline = symbols.outline.ok()?;
        (!outline.is_empty() && outline.len() < text.len()).then(|| Self {
            text: outline,
            notes: symbols.warning.into_iter().collect(),
        })
    }

    /// Every hit line of a match read, one row each (`N\t<line>`), each run
    /// of hits inside one declaration behind its head row (`S-E\t<head>`,
    /// as the symbols view states a declaration; a hit on that head is that
    /// row), and, for several patterns, the hit lines of each.
    fn hits(
        q: &LocalFetchQuery,
        ext: &super::extraction::Extraction,
        source: &Source<'_>,
    ) -> Option<Self> {
        let hits = &ext.matched_lines;
        if hits.is_empty() {
            return None;
        }
        let path = local_fetch_query::path(q);
        let text: &str = &source.text;
        let records: Vec<&str> = text.split_inclusive('\n').collect();
        // A source whose parse is estimated past the memory budget is not
        // parsed for its declarations, as its outline is not: its hits
        // stand alone.
        let parsable = octocode_syntax::structural::parse_cost(text.as_bytes())
            <= octocode_syntax::structural::parse_budget();
        let declared = parsable
            .then(|| crate::declarations::all_declarations(text, path))
            .flatten()
            .unwrap_or_default();
        let mut index = String::new();
        let mut row = |gutter: String, line: usize| {
            let record = records.get(line.wrapping_sub(1)).copied().unwrap_or("");
            index.push_str(&gutter);
            index.push(octocode_runtime_base::response::numbered::SEPARATOR);
            index.push_str(record);
            if !record.ends_with('\n') {
                index.push('\n');
            }
        };
        let mut heading: Option<(usize, usize)> = None;
        for &hit in hits {
            let declaration = crate::declarations::innermost(&declared, hit)
                .filter(|declaration| declaration.end > declaration.line);
            match declaration {
                Some(declaration) => {
                    let span = (declaration.line, declaration.end);
                    if heading != Some(span) {
                        heading = Some(span);
                        row(format!("{}-{}", span.0, span.1), span.0);
                    }
                    if hit != span.0 {
                        row(hit.to_string(), hit);
                    }
                }
                None => {
                    heading = None;
                    row(hit.to_string(), hit);
                }
            }
        }
        Some(Self {
            text: index,
            notes: Self::per_pattern(q, ext, source).into_iter().collect(),
        })
    }

    /// `Hit lines per matchString entry: "a" 3, "b" 196.` for a read of
    /// several patterns: each entry's hit lines among the read's.
    fn per_pattern(
        q: &LocalFetchQuery,
        ext: &super::extraction::Extraction,
        source: &Source<'_>,
    ) -> Option<String> {
        let patterns = local_fetch_query::match_strings(q);
        if patterns.len() < 2 {
            return None;
        }
        let text: &str = &source.text;
        let built;
        let lines = match source.offsets.as_deref() {
            Some(lines) => lines,
            None => {
                built = super::extraction::LineOffsets::new(text);
                &built
            }
        };
        let written = source.written();
        let counts = patterns
            .iter()
            .map(|pattern| {
                let lines =
                    super::extraction::pattern_lines(q, text, &written, lines, pattern).ok()?;
                let count = lines
                    .iter()
                    .filter(|line| ext.matched_lines.binary_search(line).is_ok())
                    .count();
                Some(format!("{} {count}", serde_json::to_string(pattern).ok()?))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(format!(
            "Hit lines per matchString entry: {}.",
            counts.join(", ")
        ))
    }

    /// Lead `page` with this text, and state its notes.
    fn lead(&self, page: &mut LocalFetchResult) {
        page.outline = Some(self.text.clone());
        for note in &self.notes {
            if !page.warnings.contains(note) {
                page.warnings.push(note.clone());
            }
        }
    }
}

/// The smaller fill a line page of several lines is cut to when its row, as
/// published, is wider than `share`: the share less the row's skeleton (every
/// published char but its text's), as every page budget reserves its row
/// ([`octocode_runtime_base::response::page_windows::page_chars`]: a share its skeleton
/// crowds still gives its lines half of itself, and the response pager
/// splits the row without loss). `None` when the row fits, or no smaller fill
/// than the `counted` chars its cut gave its lines sheds a line. Each refit
/// takes fewer lines than the cut before it.
fn refit(result: &LocalFetchResult, counted: usize, share: usize) -> Option<usize> {
    let text = result.content.as_deref()?;
    if result.status != ReadStatus::Success
        || result.pagination.as_ref()?.unit != octocode_contract_types::ReadProgressUnit::Lines
        || text.split_inclusive('\n').nth(1).is_none()
    {
        return None;
    }
    let row = serde_json::to_value(result).ok()?;
    let published = octocode_runtime_base::response::read_share::published_chars(&row);
    if published.row <= share {
        return None;
    }
    // The lines' own chars: a lead the row places ahead of them (its
    // outline) is not text this cut can shed.
    let lines = if result.outline.is_some() {
        let mut bare = row;
        if let Some(fields) = bare.as_object_mut() {
            fields.shift_remove(octocode_runtime_base::response::numbered::OUTLINE);
        }
        octocode_runtime_base::response::read_share::published_chars(&bare).text
    } else {
        published.text
    };
    let fill = octocode_runtime_base::response::page_windows::page_chars(
        Some(share),
        published.row - lines.min(published.row),
    );
    (fill < counted).then_some(fill)
}

/// The selected text in the view it is returned in (`mode` `None`: as is).
pub(super) struct View {
    pub(super) text: String,
    pub(super) mode: Option<ReadView>,
    pub(super) fallback: Option<ViewFallback>,
    /// The view's note for its first page (an outline's recovered parse).
    pub(super) note: Option<String>,
}

/// The row of a symbols read of minified text: no outline is made (it would
/// list minifier names, at the cost of a parse), and the read that answers
/// is a `matchString` selection, each match with its window. A compact read
/// of it is its content ([`select_view`]).
fn minified_text(q: &LocalFetchQuery, minified: Minified, total_lines: usize) -> LocalFetchResult {
    let Minified { lines, average } = minified;
    let mut result = LocalFetchResult::error(
        local_fetch_query::path(q).to_owned(),
        ErrorCode::LargeSourceWindowOnly,
        format!(
            "Minified text: {lines} line(s) averaging {average} bytes, so no symbols view is made. Select what you need with matchString, which returns each match with its window."
        ),
    );
    result.total_lines = Some(total_lines);
    result
}

/// The one shape of a page asked past the end of its view, whatever reads
/// the source (whole or streamed): nothing returned and the restart at
/// offset 0. `pagination` (`outOfRange`, its offset and the view's total)
/// states the condition; no warning restates it.
pub fn past_end(q: &LocalFetchQuery) -> NextCalls {
    let mut query = q.clone();
    local_fetch_query::set_progress(&mut query, None);
    NextCalls {
        restart: Some(FetchCall::related(query)),
        ..NextCalls::default()
    }
}

/// Same file and caller metadata, every extraction selector reset to one raw line.
pub(super) fn single_line_query(q: &LocalFetchQuery, line: usize) -> Option<LocalFetchQuery> {
    line_read(
        q,
        &[LineRange {
            start: line,
            end: line,
        }],
    )
}

/// The continued source changed since its page was cut. Pages of two file
/// versions must not be combined. The row names no restart of its own: the
/// runtime's one restart owner ([`octocode_runtime_base::response::rows::require_restart`])
/// adds the caller's whole query without its cursors, so a streamed range read restarts every range.
pub fn stale_snapshot(q: &LocalFetchQuery) -> LocalFetchResult {
    LocalFetchResult::error(
        local_fetch_query::path(q).to_owned(),
        ErrorCode::StaleSnapshot,
        octocode_runtime_base::response::result::STALE_SNAPSHOT_ERROR.into(),
    )
}

/// The refusal for a binary file: a NUL byte, or a binary head.
pub fn refuse_binary(q: &LocalFetchQuery, display_path: &str) -> LocalFetchResult {
    let mut result = LocalFetchResult::error(
        local_fetch_query::path(q).to_owned(),
        ErrorCode::BinaryFileUnsupported,
        format!(
            "Binary file unsupported: {display_path}. Read a text source file, or use structureSearch operation:\"files\" for file metadata."
        ),
    );
    // No range or matchString can make binary bytes readable; say so
    // instead of the generic "remove matchString" recovery.
    result.hints =
        vec!["Do not retry this path with other ranges; choose a text source file instead.".into()];
    // The metadata the refusal points at, as a runnable call: the file's
    // own entry of its directory's listing.
    let path = std::path::Path::new(local_fetch_query::path(q));
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        let dir = path
            .parent()
            .and_then(|dir| dir.to_str())
            .filter(|dir| !dir.is_empty())
            .unwrap_or(".");
        result.next.get_or_insert_with(NextCalls::default).view_tree = Some(
            octocode_runtime_base::response::result::Continuation::related(
                octocode_runtime_base::id::ToolId::StructureSearch,
                serde_json::json!({
                    "operation": "files", "path": dir, "maxDepth": 1,
                    "nameRegex": format!("^{}$", regex::escape(name)), "view": "details"
                }),
            )
            .build(),
        );
    }
    result
}

/// [`refuse_binary`] for a read the caller judged: when its head is a PNG or
/// JPEG that clasify can judge (`clasify_image`, decided by the caller, which
/// may know clasify's images), the refusal names the clasify `source` route
/// instead of telling the caller to pick a text file. A hint, not a ready
/// call: the questions are the caller's.
pub fn refuse_binary_with_head(
    q: &LocalFetchQuery,
    display_path: &str,
    clasify_image: bool,
) -> LocalFetchResult {
    let mut result = refuse_binary(q, display_path);
    if clasify_image {
        let path = serde_json::Value::String(local_fetch_query::path(q).to_owned());
        result.hints = vec![format!(
            "This is a PNG or JPEG image: judge it with clasify operation:\"evaluate\", source {{\"tool\":\"localFetch\",\"query\":{{\"path\":{path}}}}}, with your questions."
        )];
    }
    result
}

pub(crate) fn compress_ranges(lines: &[usize]) -> Vec<LineRange> {
    crate::line_spans::runs(lines.iter().copied())
        .into_iter()
        .map(|(start, end)| LineRange { start, end })
        .collect()
}

#[cfg(test)]
mod tests;

/// A scan the memory budget stopped before any match it held fell in the
/// selection: the empty row is partial, not a miss, and says why.
fn disclose_match_limit(row: &mut LocalFetchResult, ext: super::extraction::Extraction) {
    row.is_partial = Some(true);
    row.partial_reasons = vec![PartialReason::ScanBudget];
    row.warnings.extend(ext.warnings);
    if let Some(lead) = ext.next.text_search {
        row.next.get_or_insert_with(NextCalls::default).text_search = Some(lead);
    }
}
