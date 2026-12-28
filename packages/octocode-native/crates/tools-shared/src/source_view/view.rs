//! The view pipeline: one fetched source, one localFetch query, one result.
//! Local and remote reads use the same request-owned pipeline; source acquisition
//! stays with the caller.
#[cfg(test)]
use super::extraction::extract;
use super::regex_read::{RegexFallback, widened_read};
use super::types::*;
use super::{no_match::*, prepare::*};
use octocode_contract_types::{ErrorCode, LocalFetchQuery, ReadView};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::security::scan::ContentScan;

mod compact;
mod coverage;
mod page;
mod read_spans;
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
    process_fetched_content_with(
        q,
        bytes,
        (source_path, provider_path),
        facts,
        security,
        cancel,
        &RegexFallback::Off,
    )
}

/// [`process_fetched_content_as`] with `fallback`: whether an entry of a
/// literal `matchString` no line holds as text may read as the regex it holds.
pub fn process_fetched_content_with<S: ContentScan>(
    q: &LocalFetchQuery,
    bytes: &[u8],
    (source_path, provider_path): (&std::path::Path, &str),
    facts: &SourceFacts,
    security: &S,
    cancel: &impl CancellationCheck,
    fallback: &RegexFallback,
) -> LocalFetchResult {
    read_source(
        &FetchedSource::single(bytes),
        q,
        (source_path, provider_path),
        facts,
        security,
        cancel,
        fallback,
    )
}

/// The digest belongs to the exact buffer that was read. A local batch owns
/// that buffer once; ordinary and streamed reads borrow their input.
pub struct FetchedSource<'a> {
    bytes: std::borrow::Cow<'a, [u8]>,
    sha256: String,
    batch_scans: Option<Box<super::retained::Scans>>,
}

impl<'a> FetchedSource<'a> {
    pub fn single(bytes: &'a [u8]) -> Self {
        Self {
            bytes: std::borrow::Cow::Borrowed(bytes),
            sha256: octocode_engine::digest::sha256(bytes),
            batch_scans: None,
        }
    }

    pub fn grouped(bytes: Vec<u8>) -> FetchedSource<'static> {
        FetchedSource {
            sha256: octocode_engine::digest::sha256(&bytes),
            bytes: std::borrow::Cow::Owned(bytes),
            // Even with cross-call reuse off, sibling reads can share an
            // indexed, redacted source. This memo dies with the batch.
            batch_scans: octocode_io::memo::is_cache_bypassed().then(Box::default),
        }
    }

    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }
}

pub fn read_source<S: ContentScan>(
    input: &FetchedSource<'_>,
    q: &LocalFetchQuery,
    (source_path, provider_path): (&std::path::Path, &str),
    facts: &SourceFacts,
    security: &S,
    cancel: &impl CancellationCheck,
    fallback: &RegexFallback,
) -> LocalFetchResult {
    let bytes = input.bytes.as_ref();
    let sha256 = &input.sha256;
    // A continuation page of these bytes replays the view its cursor's
    // first page built, and only cuts its own page from it.
    let retention_for = |query, digest: &str| {
        super::retained::Retention::of(query, digest, (source_path, provider_path), facts, security)
    };
    if local_fetch_query::read_progress(q).is_some()
        && let Some(kept) = retention_for(q, sha256).and_then(|kept| kept.replay(q))
    {
        let page = Page {
            source: &kept.source,
            ext: &kept.ext,
            view: &kept.view,
            automatic: false,
            exact: None,
        };
        return warn_hidden(render(q, page, facts, source_path, cancel));
    }
    // A range or match read of bytes already scanned at this path reuses that
    // scan; a cancelled row still ends in `prepare_source`.
    let scan = super::retained::ScannedSource::of(
        input.batch_scans.as_deref(),
        q,
        sha256,
        (source_path, provider_path),
        facts,
        security,
    );
    let (scanned, leading) = scan.as_ref().map_or((None, None), |scan| {
        scan.read(q, &|| cancel.check().is_err())
    });
    let had_offsets = scanned
        .as_deref()
        .is_some_and(|cached| cached.offsets.is_some());
    let mut source = match scanned.as_deref() {
        Some(scanned) if cancel.check().is_ok() => scanned.shared(),
        _ => match prepare_source(
            q,
            bytes,
            sha256.clone(),
            facts,
            source_path,
            security,
            cancel,
        ) {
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
        drop(leading);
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
        drop(leading);
        super::extraction::extract_indexed(q, &source.text, &source.written(), &offsets)
    };
    let mut ext = match extracted {
        Ok(extraction) => extraction,
        Err(error) => {
            let page = super::pagination::tail_page_lines(
                source.text.as_bytes(),
                source.total_lines,
                super::pagination::line_page_bytes(facts.window),
            );
            return extraction_error(q, error, (source.total_lines, page));
        }
    };
    for unmatched in &mut ext.unmatched {
        *unmatched = fallback.as_written(unmatched).to_owned();
    }
    // Entries no line holds as text, that hold regex syntax, read as the
    // regex they hold; the read is kept only when it selects lines.
    if matches!(fallback, RegexFallback::Allowed)
        && (ext.count == Some(0) || !ext.unmatched.is_empty())
        && let Some(widened) = widened_read(q, &source.text, &source.written())
    {
        let mut read = read_source(
            input,
            &widened.query,
            (source_path, provider_path),
            facts,
            security,
            cancel,
            &RegexFallback::Read(widened.escaped.clone()),
        );
        if read.error.is_none() && read.selected_match_count != Some(0) {
            read.warnings.insert(0, widened.warning());
            return read;
        }
    }
    if ext.count == Some(0) {
        // A misremembered declaration head reads the file's one declaration
        // of its name, as that read of the declaration's own line.
        if let Some((declared, warning)) = declared_read(q, &source.text, &source.written()) {
            let mut read = read_source(
                input,
                &declared,
                (source_path, provider_path),
                facts,
                security,
                cancel,
                &RegexFallback::Off,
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
    // An auto read of a whole file that compacts loses its exact text, and
    // the outline its first page may lead with is read from that text: keep
    // it while the file is longer than a page, the only case that leads.
    let exact_for_lead = (local_fetch_query::automatic(q)
        && matches!(q, LocalFetchQuery::Auto6(_))
        && local_fetch_query::line_limit(q) == usize::MAX
        && ext.text.len() > super::pagination::line_page_bytes(facts.window))
    .then(|| ext.text.clone());
    let view = match select_view(q, &mut ext, &source.text, facts.window, cancel) {
        Ok(view) => view,
        Err(Refused::Minified(minified)) => {
            return minified_text(q, minified, source.total_lines);
        }
    };
    // Both a warm replay and a cold continuation use the resolved view.
    // A compact range has no exact gutter marks for a widened block. An auto
    // read that compacted stays `auto` in its continuation: the compact view
    // would drop the comments auto keeps, and a continuation page that
    // cannot shrink is served exact, as any auto page is.
    let original = q;
    let resolved;
    let applied = view.mode.unwrap_or(ReadView::Content);
    if local_fetch_query::automatic(q)
        && applied == ReadView::Compact
        && !local_fetch_query::has_matches(q)
    {
        ext.matched_lines.clear();
    }
    let q = if local_fetch_query::automatic(q) && applied != ReadView::Compact {
        resolved = match local_fetch_query::updated(q, serde_json::json!({"view": applied})) {
            Ok(query) => query,
            Err(error) => {
                return LocalFetchResult::error(
                    local_fetch_query::path(q).to_owned(),
                    ErrorCode::Decode,
                    error.to_string(),
                );
            }
        };
        &resolved
    } else {
        q
    };
    let page = Page {
        source: &source,
        ext: &ext,
        view: &view,
        automatic: local_fetch_query::automatic(original),
        exact: exact_for_lead.as_deref(),
    };
    let result = warn_hidden(render(q, page, facts, source_path, cancel));
    if result
        .next
        .as_ref()
        .is_some_and(|next| next.continue_window.is_some())
        && let Some(retention) = retention_for(q, &source.sha256)
    {
        retention.keep(&result, source, ext, view);
    }
    result
}

/// States the one hidden-character warning of the text `result` shows
/// ([`super::invisible`]); the text itself is left exact.
fn warn_hidden(mut result: LocalFetchResult) -> LocalFetchResult {
    let Some(content) = result.content.as_deref() else {
        return result;
    };
    let numbered = matches!(result.view, Some(ReadView::Compact | ReadView::Symbols));
    let mut windows = result.source_line_ranges.iter();
    let mut window = 0..0;
    let mut shown = 0;
    let rows = content.split_inclusive('\n').filter_map(|row| {
        use octocode_runtime_base::response::numbered::{is_separator, span_row};
        if numbered {
            let (line, _, text) = span_row(row)?;
            return Some((None, usize::try_from(line).ok()?, text));
        }
        if window.is_empty() {
            // Only where a window ended is this a marker: inside one, the
            // same text is a source line.
            if is_separator(row) {
                return None;
            }
            if let Some(next) = windows.next() {
                window = next.start..next.end + 1;
            }
        }
        // Past the last window, the row is a further piece of its last line.
        shown = window.next().unwrap_or(shown);
        Some((None, shown, row))
    });
    if let Some(warning) = super::invisible::warning(rows) {
        result.warnings.push(warning);
    }
    result
}

/// The view a page is cut from.
#[derive(Clone, Copy)]
struct Page<'a> {
    source: &'a Source<'a>,
    ext: &'a super::extraction::Extraction,
    view: &'a View,
    /// The read left its view to the auto choice: its first page may lead
    /// with the file's outline whatever view the choice made.
    automatic: bool,
    /// The exact text of a whole auto read whose view is a compact layout.
    exact: Option<&'a str>,
}

/// Cut this page from its view and build its row.
fn render(
    q: &LocalFetchQuery,
    page: Page<'_>,
    facts: &SourceFacts,
    source_path: &std::path::Path,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let Page {
        source, ext, view, ..
    } = page;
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
    // Only a complete remote source has an immutable commit for the reads of
    // a declaration's unread lines. Only a fresh read names them: a page or
    // a saved remainder (`readProgress`) continues a read that already did.
    let remote = !facts.local_file
        && facts.byte_origin.is_none()
        && local_fetch_query::read_progress(q).is_none();
    let declarations = if remote {
        coverage::declarations(q, source)
    } else {
        vec![]
    };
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
        if remote {
            coverage::disclose(q, &mut result, &declarations);
        }
        if lead.is_none() && overflows(&result) {
            lead = Some(Lead::of(q, &page, facts, true));
        }
        if let Some(Some(lead)) = &lead {
            lead.lead(&mut result);
        }
        match facts
            .window
            .and_then(|share| refit(&result, counted, share))
        {
            Some(less) => fill = Some(less),
            None => {
                // A large [hits] index can fit while repeating all its spans
                // as related range requests would overflow even the smallest
                // normal cut. Refill once without those optional duplicates.
                // Keep the index, source, and any coverage continuations.
                if let Some(Some(index)) = &mut lead
                    && !index.read_spans.is_empty()
                    && !fits_share(&result, facts.window)
                {
                    index.read_spans.clear();
                    fill = None;
                    continue;
                }
                if lead.is_none()
                    && result.status == ReadStatus::Success
                    && result
                        .pagination
                        .as_ref()
                        .is_none_or(|page| page.offset == 0 && !page.has_more)
                    && let Some(one_page) = Lead::of(q, &page, facts, false)
                {
                    let mut with_lead = result.clone();
                    one_page.lead(&mut with_lead);
                    if fits_share(&with_lead, facts.window) {
                        return with_lead;
                    }
                }
                return result;
            }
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
/// ([`octocode_runtime_base::response::numbered::OUTLINE`]), bounded by that
/// page: a block that takes at most half the row's share, so the page still
/// carries the file's lines after it (line 1 of a whole read). A whole read
/// leads with the file's outline as `view:"symbols"` gives it, else with its
/// top-level declarations and their member counts, each less the rows whose
/// lines the page shows whole ([`past_page`]), else with nothing (and
/// the row offers the symbols read); a `matchString` read whose windows are
/// wider than its hit lines (`contextLines`, `block`) leads with every hit
/// line number under its declaration's span. Each block opens with a marker
/// line ([`OUTLINE_MARKER`], [`TOP_LEVEL_MARKER`], [`HITS_MARKER`]), so no row
/// of it reads as a source row. The page's lines still page as before and
/// its continuation reads on from them, so the walk reads every line once.
struct Lead {
    text: String,
    /// What the page states beside it: an outline's recovered-parse note, a
    /// read of several patterns' hits per pattern.
    notes: Vec<String>,
    /// The read the row offers when no outline fits its first page.
    symbols: Option<LocalFetchQuery>,
    /// An outline of the whole file ([`Self::overview`]): the page it leads
    /// leaves out the rows it shows whole ([`past_page`]).
    outline: bool,
    /// The read of the declaration spans the `[hits]` index names.
    read_spans: Vec<LocalFetchQuery>,
}

/// The marker line of a lead that is the file's outline, less the rows its
/// page shows whole ([`past_page`]).
pub const OUTLINE_MARKER: &str = "[outline]";

/// One `[hits]` row's run: the declaration span and name holding its hits
/// (`None` outside every declaration), and the hit lines.
type HitRun<'a> = (Option<(usize, usize, &'a str)>, Vec<usize>);
/// The marker line of a lead that lists the file's top-level declarations.
pub const TOP_LEVEL_MARKER: &str = "[outline: top level]";
/// The marker line of a lead that lists a match read's hit lines.
pub const HITS_MARKER: &str = "[hits]";

#[cfg(test)]
thread_local! {
    /// Outlines built for a lead on this thread: a walk builds one, on its
    /// first page.
    pub(super) static OUTLINE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Lead {
    /// The lead of a first page cut from a whole view (no `readProgress`, no
    /// streamed window) of the exact text, within half the row's share.
    fn of(
        q: &LocalFetchQuery,
        page: &Page<'_>,
        facts: &SourceFacts,
        overflowing: bool,
    ) -> Option<Self> {
        let Page {
            source,
            ext,
            view,
            automatic,
            exact,
        } = *page;
        if local_fetch_query::read_progress(q).is_some()
            || (view.mode.is_some() && !automatic)
            || facts.byte_origin.is_some()
            || facts.file_lines.is_some()
        {
            return None;
        }
        let room = octocode_runtime_base::response::page_windows::row_window(facts.window) / 2;
        // An auto read of a whole file (no `limit`, ranges or matches) leads
        // like one that left its view out, from its exact text: its view may
        // be a compact layout of it.
        if automatic
            && overflowing
            && matches!(q, LocalFetchQuery::Content0(_) | LocalFetchQuery::Auto6(_))
            && local_fetch_query::line_limit(q) == usize::MAX
        {
            let text = if view.mode.is_some() {
                exact?
            } else {
                &view.text
            };
            return Self::overview(q, text, room);
        }
        if view.mode.is_some() {
            return None;
        }
        match q {
            LocalFetchQuery::Content0(asked)
                if overflowing && asked.view.is_none() && asked.limit.is_none() =>
            {
                Self::overview(q, &view.text, room)
            }
            LocalFetchQuery::ContentMatchString(_) if ext.match_windows.is_empty() => {
                Self::hits(q, ext, source, room, overflowing)
            }
            _ => None,
        }
    }

    /// The outline of a whole file's declarations, or of a Markdown file's
    /// headings, when smaller than the file and within `room`; else its
    /// top-level declarations with their member counts within `room`; else
    /// no block, and the symbols read the row offers. Plain text and data
    /// have none.
    fn overview(q: &LocalFetchQuery, text: &str, room: usize) -> Option<Self> {
        let path = local_fetch_query::path(q);
        let symbols_read =
            || local_fetch_query::updated(q, serde_json::json!({"view": "symbols"})).ok();
        let fits = |block: &str| octocode_engine::json_size::string_body_units(block) <= room;
        let block = |marker: &str, rows: &str| {
            let mut block = String::with_capacity(marker.len() + rows.len() + 2);
            block.push_str(marker);
            block.push('\n');
            block.push_str(rows);
            block
        };
        // An outline of more rows than the room holds at their shortest is
        // not rendered: a file of many declarations (a 300,000-line one)
        // would pay its whole outline only to leave it out.
        let rows = outline_rows(text, path);
        if rows.is_none_or(|rows| rows.saturating_mul(min_row_units()) <= room) {
            #[cfg(test)]
            OUTLINE_BUILDS.with(|builds| builds.set(builds.get() + 1));
            let symbols = super::outline::declared_outline(text, path).ok()?;
            let outline = symbols.outline.ok()?;
            if outline.is_empty() || outline.len() >= text.len() {
                return None;
            }
            let whole = block(OUTLINE_MARKER, &outline);
            if fits(&whole) {
                return Some(Self {
                    text: whole,
                    notes: symbols.warning.into_iter().collect(),
                    symbols: None,
                    outline: true,
                    read_spans: Vec::new(),
                });
            }
        }
        rows?;
        let top = top_level_outline(text, path)
            .map(|rows| block(TOP_LEVEL_MARKER, &rows))
            .filter(|top| fits(top))
            .unwrap_or_default();
        Some(Self {
            text: top,
            notes: Vec::new(),
            symbols: symbols_read(),
            outline: true,
            read_spans: Vec::new(),
        })
    }

    /// Every hit line number of a match read, each run of hits inside one
    /// multi-line declaration or Markdown section behind its span and name
    /// (`S-E:name (hits a, b)`), when the block fits `room`, and, for several
    /// patterns, the hit lines of each. On a one-page read (not `block:true`)
    /// it leads when at least one hit's enclosing declaration or section
    /// extends outside the returned windows, and names each such span once
    /// (`S-E:name`): the body already shows every hit line. On an
    /// overflowing read it leads when windows are wider than hit lines or a
    /// hit sits in a multi-line declaration or section.
    fn hits(
        q: &LocalFetchQuery,
        ext: &super::extraction::Extraction,
        source: &Source<'_>,
        room: usize,
        overflowing: bool,
    ) -> Option<Self> {
        let hits = &ext.matched_lines;
        let block = local_fetch_query::block(q);
        if hits.is_empty() || (!overflowing && block) {
            return None;
        }
        let context = local_fetch_query::context_lines(q);
        let has_window = context.before > 0 || context.after > 0 || block;
        let path = local_fetch_query::path(q);
        let text: &str = &source.text;
        // A source whose parse is estimated past the memory budget is not
        // parsed for its declarations, as its outline is not: its hits
        // stand alone.
        let parsable = !text.is_empty()
            && octocode_syntax::structural::parse_cost(text.as_bytes())
                <= octocode_syntax::structural::parse_budget();
        let declared = parsable
            .then(|| {
                crate::declarations::all_declarations(text, path)
                    .or_else(|| super::block::sections(text, path))
            })
            .flatten()
            .unwrap_or_default();
        // Each run of hits inside one declaration is a span row with its
        // hits as the tag, `S-E:name (hits a, b)`; a run outside any is
        // `F:(hits a, b)`: the outline rows' grammar, never a context row's.
        let mut runs: Vec<HitRun<'_>> = Vec::new();
        let owners = super::block::hit_owners(&declared, hits, |d| (d.start, d.end));
        for (&hit, owner) in hits.iter().zip(owners) {
            let span = owner
                .filter(|declaration| {
                    declaration.end > declaration.line && !declaration.name.is_empty()
                })
                .map(|declaration| (declaration.line, declaration.end, declaration.name.as_str()));
            match runs.last_mut() {
                Some((open, lines))
                    if open.map(|(line, end, _)| (line, end))
                        == span.map(|(line, end, _)| (line, end)) =>
                {
                    lines.push(hit);
                }
                _ => runs.push((span, vec![hit])),
            }
        }
        let sectioned = super::sections::sectioned(path);
        if overflowing && !has_window && runs.iter().all(|(span, _)| span.is_none()) {
            return None;
        }
        let mut index = String::from(HITS_MARKER);
        index.push('\n');
        // A one-page read's body shows every hit as an `N:` row: its lead
        // names each declaration around them once, `S-E:name`, and lists no
        // hit line again; a paged read lists them, as later pages hold some.
        let mut named = std::collections::HashSet::new();
        for (span, lines) in &runs {
            let listed = || {
                lines
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            match span {
                Some((line, end, name)) if overflowing => {
                    octocode_runtime_base::response::numbered::push_span(
                        &mut index,
                        *line,
                        *end,
                        &format!("{name} (hits {})", listed()),
                    );
                }
                Some((line, end, name)) => {
                    // The next heading establishes the previous section's
                    // end. A declaration needs only its own closing line.
                    let through = *end + usize::from(sectioned && *end < source.total_lines);
                    if super::extraction::covers(&ext.match_ranges, *line, through)
                        || !named.insert((*line, *end))
                    {
                        continue;
                    }
                    octocode_runtime_base::response::numbered::push_span(
                        &mut index, *line, *end, name,
                    );
                }
                None if overflowing => octocode_runtime_base::response::numbered::push_numbered(
                    &mut index,
                    lines[0],
                    &format!("(hits {})", listed()),
                ),
                None => continue,
            }
            index.push('\n');
        }
        if (!overflowing && named.is_empty())
            || octocode_engine::json_size::string_body_units(&index) > room
        {
            return None;
        }
        let read_spans = if overflowing {
            read_spans::read_spans(q, &runs)
        } else {
            Vec::new()
        };
        Some(Self {
            text: index,
            read_spans,
            notes: overflowing
                .then(|| Self::per_pattern(q, ext, source))
                .flatten()
                .into_iter()
                .collect(),
            symbols: None,
            outline: false,
        })
    }

    /// `Hit lines per entry, in order: 15, 19, 0.` for a paged read of several
    /// patterns whose entries hit different numbers of lines: each entry's
    /// hit lines among the read's, in the order the entries were sent (the
    /// caller holds the entries; the counts say which one fills the pages).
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
                Some(
                    lines
                        .iter()
                        .filter(|line| ext.matched_lines.binary_search(line).is_ok())
                        .count(),
                )
            })
            .collect::<Option<Vec<_>>>()?;
        if counts.windows(2).all(|pair| pair[0] == pair[1]) {
            return None;
        }
        let counts = counts.iter().map(ToString::to_string).collect::<Vec<_>>();
        Some(format!(
            "Hit lines per entry, in order: {}.",
            counts.join(", ")
        ))
    }

    /// Lead `page` with this text, and state its notes; with no text, offer
    /// the symbols read in its place.
    fn lead(&self, page: &mut LocalFetchResult) {
        if !self.text.is_empty() {
            page.outline = Some(match page.content.as_deref() {
                Some(shown) if self.outline => past_page(&self.text, shown),
                _ => self.text.clone(),
            });
        }
        for note in &self.notes {
            if !page.warnings.contains(note) {
                page.warnings.push(note.clone());
            }
        }
        if !self.read_spans.is_empty() {
            let next = page.next.get_or_insert_with(NextCalls::default);
            if next.read_spans.is_empty() {
                next.read_spans = self
                    .read_spans
                    .iter()
                    .map(|read| FetchCall::needed(read.clone()))
                    .collect();
            }
        }
        if let Some(symbols) = &self.symbols {
            let next = page.next.get_or_insert_with(NextCalls::default);
            if next.read.is_none() {
                next.read = Some(FetchCall::needed(symbols.clone()));
            }
        }
    }
}

/// Outline block `block` (its marker line, then its rows) less the rows
/// page 1 shows whole: `shown` is that page's text from line 1, and a row
/// whose span ends on one of its complete lines (`A-B:` ends on B, an
/// import run's `(lines A-B)` on B, a plain `N:` row on N) repeats lines
/// the page states. The whole block when no row would stay, so the block
/// still says what the file declares.
fn past_page(block: &str, shown: &str) -> String {
    use octocode_runtime_base::response::numbered::span_row;
    let shown = u64::try_from(shown.matches('\n').count()).unwrap_or(u64::MAX);
    let ends_after = |row: &str| {
        span_row(row).is_none_or(|(start, end, text)| {
            let run = text
                .strip_suffix(')')
                .and_then(|text| text.rsplit_once(" (lines "))
                .and_then(|(_, span)| span.split_once('-'))
                .and_then(|(_, last)| last.parse::<u64>().ok());
            end.or(run).unwrap_or(start) > shown
        })
    };
    let Some((marker, rows)) = block.split_once('\n') else {
        return block.to_owned();
    };
    let mut past = String::with_capacity(block.len());
    past.push_str(marker);
    let mut kept = false;
    for row in rows.split('\n').filter(|row| ends_after(row)) {
        kept |= !row.is_empty();
        past.push('\n');
        past.push_str(row);
    }
    if kept { past } else { block.to_owned() }
}

/// The fewest response chars one outline row takes: a one-digit gutter
/// ([`numbered::gutter_units`]), one character and its line break, the break
/// escaped.
///
/// [`numbered::gutter_units`]: octocode_runtime_base::response::numbered::gutter_units
fn min_row_units() -> usize {
    octocode_runtime_base::response::numbered::gutter_units(1) + 1 + 2
}

/// The rows `text`'s outline has at least: its declarations' distinct name
/// lines (a Markdown file: its headings); `None` when no declaration
/// document reads it, or its parse is estimated past the memory budget.
fn outline_rows(text: &str, path: &str) -> Option<usize> {
    if octocode_syntax::structural::parse_cost(text.as_bytes())
        > octocode_syntax::structural::parse_budget()
    {
        return None;
    }
    match crate::declarations::file_document(text, path) {
        Some(document) => {
            let mut lines: Vec<u32> = document
                .declarations
                .iter()
                .map(|declaration| declaration.selection_range.start.line)
                .collect();
            lines.sort_unstable();
            lines.dedup();
            Some(lines.len())
        }
        None => super::sections::sections(text, path).map(|sections| sections.len()),
    }
}

/// The top-level declarations of `text` (a Markdown file: its outermost
/// headings), one outline row each, `S-E:<kind> <name>`
/// ([`numbered::push_span`]), with ` (members N)` for a declaration that
/// holds N declarations: the rows of the outline's first level. `None` when
/// the file has no declaration document.
///
/// [`numbered::push_span`]: octocode_runtime_base::response::numbered::push_span
fn top_level_outline(text: &str, path: &str) -> Option<String> {
    use octocode_runtime_base::response::numbered::push_span;
    use std::fmt::Write as _;
    let mut rows = String::new();
    if let Some(document) = crate::declarations::file_document(text, path) {
        let mut members = std::collections::HashMap::<&str, usize>::new();
        for declaration in &document.declarations {
            if let Some(parent) = declaration.parent.as_deref() {
                *members.entry(parent).or_default() += 1;
            }
        }
        for declaration in document.declarations.iter().filter(|d| d.parent.is_none()) {
            let declared = crate::declarations::Declared::of(declaration);
            push_span(
                &mut rows,
                declared.line,
                declared.end,
                &format!("{} {}", declaration.kind, declaration.name),
            );
            if let Some(count) = members.get(declaration.id.as_str()) {
                let _ = write!(rows, " (members {count})");
            }
            rows.push('\n');
        }
    } else {
        let sections = super::sections::sections(text, path)?;
        let top = sections.iter().map(|section| section.level).min()?;
        for section in sections.iter().filter(|section| section.level == top) {
            let count = sections
                .iter()
                .filter(|inner| {
                    inner.level > top && section.line < inner.line && inner.line <= section.end
                })
                .count();
            push_span(
                &mut rows,
                section.line,
                section.end,
                &format!("{} {}", "#".repeat(top), section.name),
            );
            if count > 0 {
                let _ = write!(rows, " (members {count})");
            }
            rows.push('\n');
        }
    }
    (!rows.is_empty()).then_some(rows)
}

fn fits_share(result: &LocalFetchResult, share: Option<usize>) -> bool {
    let Some(share) = share else {
        return true;
    };
    serde_json::to_value(result).ok().is_some_and(|row| {
        octocode_runtime_base::response::read_share::published_chars(&row).row <= share
    })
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
    let reserve = published.row.saturating_sub(lines);
    // A hit index can occupy its entire half-page allowance. Once no
    // duplicate range leads remain, make room for the cursor and metadata
    // too, instead of forcing a second display page for a few source lines.
    let fill = if result
        .outline
        .as_deref()
        .is_some_and(|s| s.starts_with(HITS_MARKER))
        && result
            .next
            .as_ref()
            .is_none_or(|next| next.read_spans.is_empty())
        && reserve < share
    {
        share - reserve
    } else {
        octocode_runtime_base::response::page_windows::page_chars(Some(share), reserve)
    };
    // Key paths grow with the selected lines. Charging the whole map as
    // fixed overhead can hit the half-window floor even when the joint
    // evidence is too wide. Scale the text and keys together, then measure
    // the actual cut again (a single indivisible line still progresses).
    if !result.match_keys.is_empty() && counted > 0 {
        let proportional = counted.saturating_mul(share) / published.row;
        return Some(proportional.min(counted - 1));
    }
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
