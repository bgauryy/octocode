//! The read result and its wire form.
use super::{DeclaredBlock, LineRange, NextCalls, Pagination, PartialReason, ViewFallback};
use octocode_contract_types::{ErrorCode, ReadProgressUnit, ReadView};
use serde::Serialize;

/// What a read produced; the row's wire `status` is its [`Self::row_status`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStatus {
    Success,
    Empty,
    Error,
}

impl ReadStatus {
    /// The row's wire `status`: none for a success.
    pub fn row_status(self) -> Option<&'static str> {
        match self {
            Self::Success => None,
            Self::Empty => Some("empty"),
            Self::Error => Some("error"),
        }
    }
}

/// Internal read result. Rust callers see every field; the wire form (the
/// manual `Serialize` below) omits values an agent can already derive from
/// another emitted field.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalFetchResult {
    pub path: String,
    pub status: ReadStatus,
    pub resource_missing: bool,
    pub source_sha256: Option<String>,
    pub content: Option<String>,
    /// The file's outline, as `view:"symbols"` gives it, on the first page of
    /// a whole read that does not fit its page: publication places it ahead
    /// of the page's lines ([`octocode_runtime_base::response::numbered`]).
    pub outline: Option<String>,
    /// Every line of the source ends in `\r\n` and this page is a raw line
    /// page: numbering shows its rows without the `\r`
    /// ([`octocode_runtime_base::response::numbered::CRLF`]).
    pub crlf: bool,
    pub view: Option<ReadView>,
    pub view_fallback: Option<ViewFallback>,
    pub error_code: Option<ErrorCode>,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub hints: Vec<String>,
    pub total_lines: Option<usize>,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub source_line_ranges: Vec<LineRange>,
    /// The source line a byte page's text opens inside (`continuesLine`):
    /// its first row is a later piece of that line, and takes no gutter.
    pub continues_line: Option<usize>,
    pub match_ranges: Vec<LineRange>,
    pub matched_lines: Vec<usize>,
    /// A widened selection can have pages containing only surrounding lines.
    /// On these pages an empty hit list is significant to the gutter writer.
    pub context_only: bool,
    /// JSON and TOML sources: each matched line's key path (`matchKeys`).
    pub match_keys: Vec<(usize, String)>,
    /// The declarations a `block:true` match read widened hits to.
    pub blocks: Vec<DeclaredBlock>,
    /// A read's first page: the `matchString` entries, as written, that
    /// matched nothing while others matched. Not serialized: each tool
    /// states it in its own form (a warning, or `matchNotFound`).
    pub unmatched: Vec<String>,
    pub selected_match_count: Option<usize>,
    /// A match read: the masked secret spans of the source it searched, whatever
    /// the match strings (`maskedSpans`); absent when none.
    pub masked_spans: Option<usize>,
    pub returned_bytes: Option<usize>,
    pub returned_lines: Option<usize>,
    pub pagination: Option<Pagination>,
    pub is_partial: Option<bool>,
    pub partial_reasons: Vec<PartialReason>,
    pub terminal_limit: Option<bool>,
    /// The requested offset is past the end of the selected view; emitted as
    /// `pagination.outOfRange`.
    pub out_of_range: bool,
    pub next: Option<NextCalls>,
    /// A later page of a read: the read-wide facts (`totalLines`, `blocks`,
    /// an unclassified `selectedMatchCount`) were stated on its first page,
    /// so the wire form leaves them out and `pagination` states its total.
    pub continued: bool,
    /// `content` as a piece of the text its whole source was judged as
    /// (`None`: a view or window the whole-source pass did not return).
    /// Never serialized: the output gate reads it beside the row.
    pub judged: Option<octocode_runtime_base::security::JudgedLeaf>,
}
impl LocalFetchResult {
    /// The judged leaves of this result's wire form ([`Serialize`]):
    /// `content` when [`Self::judged`] holds it.
    pub fn judged_leaves(&self) -> octocode_runtime_base::security::JudgedLeaves {
        let mut leaves = octocode_runtime_base::security::JudgedLeaves::default();
        if let Some(leaf) = &self.judged
            && self.content.is_some()
        {
            leaves.mark("/content", leaf.clone());
        }
        leaves
    }
}
impl LocalFetchResult {
    /// A result with `status` and every other field empty.
    pub fn blank(status: ReadStatus) -> Self {
        Self {
            path: String::new(),
            status,
            resource_missing: false,
            source_sha256: None,
            content: None,
            outline: None,
            crlf: false,
            view: None,
            view_fallback: None,
            error_code: None,
            error: None,
            warnings: vec![],
            hints: vec![],
            total_lines: None,
            start_line: None,
            end_line: None,
            source_line_ranges: vec![],
            continues_line: None,
            match_ranges: vec![],
            matched_lines: vec![],
            context_only: false,
            match_keys: vec![],
            blocks: vec![],
            unmatched: vec![],
            selected_match_count: None,
            masked_spans: None,
            returned_bytes: None,
            returned_lines: None,
            pagination: None,
            is_partial: None,
            partial_reasons: vec![],
            terminal_limit: None,
            out_of_range: false,
            next: None,
            continued: false,
            judged: None,
        }
    }

    /// An error row for the read of `path`: every row names its file.
    pub fn error(path: String, code: ErrorCode, message: String) -> Self {
        Self {
            path,
            error_code: Some(code),
            error: Some(message),
            ..Self::blank(ReadStatus::Error)
        }
    }

    /// Ends the row at a limit no continuation lifts, as
    /// [`octocode_runtime_base::response::paging::terminal_limit`] marks a JSON row: partial for
    /// `reason`, and `terminalLimit`.
    pub fn terminal_limit(&mut self, reason: PartialReason) {
        self.is_partial = Some(true);
        self.terminal_limit = Some(true);
        if !self.partial_reasons.contains(&reason) {
            self.partial_reasons.push(reason);
        }
    }
}

impl LocalFetchResult {
    /// The emitted `[startLine, endLine]` span equals the single emitted
    /// source-line range, so repeating it is redundant.
    fn window_is_source_range(&self) -> bool {
        match (
            self.start_line,
            self.end_line,
            self.source_line_ranges.as_slice(),
        ) {
            (Some(start), Some(end), [range]) => range.start == start && range.end == end,
            _ => false,
        }
    }
    /// The page's source lines are exactly its hit lines: an as-is view whose
    /// located lines (numbered `NN\t` in the row) all hit.
    fn every_shown_line_is_a_hit(&self) -> bool {
        if self.view.is_some() || self.source_line_ranges.is_empty() {
            return false;
        }
        let shown: usize = self
            .source_line_ranges
            .iter()
            .map(|range| range.end.saturating_sub(range.start).saturating_add(1))
            .sum();
        let mut hits = self.matched_lines.clone();
        hits.dedup();
        shown == hits.len()
            && hits.iter().all(|line| {
                self.source_line_ranges
                    .iter()
                    .any(|range| (range.start..=range.end).contains(line))
            })
            && !self.shows_inner_empty_line()
    }

    /// Whether a window of the page holds an empty line (`\n` alone) past
    /// its first and before its last: publication leaves such a line out
    /// unless `matchedLines` names it
    /// ([`octocode_runtime_base::response::numbered::EMPTY_LINE`]), so a page
    /// whose every line is a hit still names them.
    fn shows_inner_empty_line(&self) -> bool {
        let Some(content) = self.content.as_deref() else {
            return false;
        };
        let mut rows = content
            .split_inclusive('\n')
            .filter(|record| !octocode_runtime_base::response::numbered::is_separator(record));
        self.source_line_ranges.iter().any(|range| {
            (range.start..=range.end).any(|line| {
                rows.next().is_some_and(|record| {
                    line != range.start
                        && line != range.end
                        && record == octocode_runtime_base::response::numbered::EMPTY_LINE
                })
            })
        })
    }
    /// The matched line ranges this page shows: each clipped to the page's
    /// source lines, so a later page never restates hits an earlier one sent.
    /// A minified page's are clipped where its rows are read. Without source
    /// lines (a byte page) only the first page carries them.
    fn page_match_ranges(&self) -> Vec<LineRange> {
        if self.view == Some(ReadView::Compact) {
            return self.match_ranges.clone();
        }
        if self.source_line_ranges.is_empty() {
            let first_page = self.pagination.as_ref().is_none_or(|page| page.offset == 0);
            return if first_page {
                self.match_ranges.clone()
            } else {
                Vec::new()
            };
        }
        self.match_ranges
            .iter()
            .flat_map(|hit| {
                self.source_line_ranges.iter().filter_map(move |shown| {
                    let start = hit.start.max(shown.start);
                    let end = hit.end.min(shown.end);
                    (start <= end).then_some(LineRange { start, end })
                })
            })
            .collect()
    }
    fn match_ranges_are_redundant(&self, ranges: &[LineRange]) -> bool {
        ranges == self.source_line_ranges.as_slice()
            || match (self.start_line, self.end_line, ranges) {
                (Some(start), Some(end), [range]) => range.start == start && range.end == end,
                _ => false,
            }
    }
}

/// Wire view of [`Pagination`]: the view total in `unit`. A line view's
/// total is stated only when it differs from the top-level `totalLines`; a
/// byte view always states its total in bytes (a selection's byte page
/// placed in its source states the file's, as its offset names the file's
/// bytes). `hasMore` is the reader's walk, never `offset + length < total`:
/// a selection ends before the file does, and a match-first long line is
/// not read in offset order.
struct PaginationWire<'a> {
    page: &'a Pagination,
    source_lines: Option<usize>,
    out_of_range: bool,
}
impl Serialize for PaginationWire<'_> {
    /// The one window shape ([`octocode_runtime_base::response::pages::SpanFacts`]), with
    /// `total` dropped when it repeats `totalLines` and `outOfRange` added.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let page = self.page;
        // A selection's byte page names its source's bytes (`placed`); a line
        // page of a read that pages a line in bytes states those bytes too.
        let (unit, offset, length, total) = match (page.unit, page.placed, page.in_bytes) {
            (ReadProgressUnit::Lines, _, Some(bytes)) => {
                ("bytes", bytes.offset, bytes.length, bytes.total)
            }
            (ReadProgressUnit::Lines, _, None) => {
                ("lines", page.offset, page.length, page.total_lines)
            }
            (ReadProgressUnit::Bytes, Some((offset, total)), _) => {
                ("bytes", offset, page.length, total)
            }
            (ReadProgressUnit::Bytes, None, _) => {
                ("bytes", page.offset, page.length, page.total_bytes)
            }
        };
        let mut facts =
            octocode_runtime_base::response::pages::SpanFacts::window(unit, offset, length, total)
                .out_of_range(self.out_of_range)
                .walked(page.has_more);
        if unit == "lines" && self.source_lines == Some(total) {
            facts = facts.without_total();
        }
        let block = facts.to_value();
        block.serialize(serializer)
    }
}

fn opt<M: serde::ser::SerializeMap, T: Serialize>(
    map: &mut M,
    key: &'static str,
    value: &Option<T>,
) -> Result<(), M::Error> {
    match value {
        Some(value) => map.serialize_entry(key, value),
        None => Ok(()),
    }
}

fn list<M: serde::ser::SerializeMap, T: Serialize>(
    map: &mut M,
    key: &'static str,
    values: &[T],
) -> Result<(), M::Error> {
    if values.is_empty() {
        Ok(())
    } else {
        map.serialize_entry(key, values)
    }
}

impl LocalFetchResult {
    /// Where the returned text sits in the source: totals, the line span,
    /// and the hits on this page, each only when not derivable from another.
    /// A page with no text (nothing selected, minified away or past the
    /// end) locates nothing: its leads carry the coordinates to read, and
    /// its zeros (no hit line, no selected match) are what `content:""` and
    /// the row's `empty` status already say; a count of matches selected on
    /// other pages stays. The read-wide facts stand on the read's first page
    /// only ([`Self::continued`]).
    fn serialize_anchors<M: serde::ser::SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
        opt(map, "totalLines", &self.read_wide(self.total_lines))?;
        opt(map, "maskedSpans", &self.read_wide(self.masked_spans))?;
        // The count is the whole read's, stated once.
        let selected = self.read_wide(self.selected_match_count);
        if self.has_no_text() {
            if !self.matched_lines.is_empty() {
                map.serialize_entry("matchedLines", &self.matched_lines)?;
            }
            let selected = selected.filter(|count| *count > 0);
            return opt(map, "selectedMatchCount", &selected);
        }
        // Hit identity is not derivable from the text when the page shows
        // context: it can contain only context, including text identical to a
        // hit. When every shown line is a hit, the line numbers say it.
        if (self.context_only
            || self.selected_match_count.is_some()
            || !self.matched_lines.is_empty())
            && !self.every_shown_line_is_a_hit()
        {
            map.serialize_entry("matchedLines", &self.matched_lines)?;
        }
        if !self.window_is_source_range() {
            opt(map, "startLine", &self.start_line)?;
            opt(map, "endLine", &self.end_line)?;
        }
        list(map, "sourceLineRanges", &self.source_line_ranges)?;
        opt(map, "continuesLine", &self.continues_line)?;
        let match_ranges = self.page_match_ranges();
        if !self.match_ranges_are_redundant(&match_ranges) {
            list(map, "matchRanges", &match_ranges)?;
        }
        if !self.match_keys.is_empty() {
            map.serialize_entry("matchKeys", &crate::match_keys::MatchKeys(&self.match_keys))?;
        }
        // A source match can cover several lines; its count is distinct,
        // unless the page's own hit rows state it.
        let selected = selected.filter(|count| !self.hit_rows_state_count(*count));
        opt(map, "selectedMatchCount", &selected)?;
        Ok(())
    }

    /// `count` (occurrences) is what this page's `"<line>:"` rows state: the
    /// rows are the exact text (no minified or outline view, located lines)
    /// and show every hit, one occurrence each. Several on one line, a hit
    /// line not shown, or hits on later pages make `count` exceed the shown
    /// hit lines, so it stays; so does the count of a hit on a row without a
    /// number: the continued piece of a line, or text the gutter does not
    /// number ([`octocode_runtime_base::response::numbered::omits_bytes`]).
    fn hit_rows_state_count(&self, count: usize) -> bool {
        if !matches!(self.view, None | Some(ReadView::Content))
            || self.source_line_ranges.is_empty()
            || self.content.as_deref().is_some_and(|text| {
                text.split_inclusive('\n')
                    .any(octocode_runtime_base::response::numbered::omits_bytes)
            })
        {
            return false;
        }
        let shown = |line: &usize| {
            self.continues_line != Some(*line)
                && self
                    .source_line_ranges
                    .iter()
                    .any(|range| (range.start..=range.end).contains(line))
        };
        let mut hits = self.matched_lines.clone();
        hits.sort_unstable();
        hits.dedup();
        count > 0 && count == hits.len() && hits.iter().all(shown)
    }

    /// `fact`, a fact of the whole read: stated on its first page only.
    fn read_wide<T: Copy>(&self, fact: Option<T>) -> Option<T> {
        fact.filter(|_| !self.continued)
    }

    /// What the row states about its source beside the text. Size counters
    /// stay internal: `totalLines` and the page's own text say what an agent
    /// needs, and the reader only measures with them.
    fn serialize_counters<M: serde::ser::SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
        // `content:""` states that no line returned.
        let returned = self
            .returned_lines
            .filter(|lines| *lines > 0 || !self.has_no_text());
        opt(map, "returnedLines", &returned)
    }

    /// The page returned no text: `content` is present and empty.
    fn has_no_text(&self) -> bool {
        self.content.as_deref().is_some_and(str::is_empty)
    }
}

impl Serialize for LocalFetchResult {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        if !self.path.is_empty() {
            map.serialize_entry("path", &self.path)?;
        }
        opt(&mut map, "content", &self.content)?;
        opt(
            &mut map,
            octocode_runtime_base::response::numbered::OUTLINE,
            &self.outline,
        )?;
        if self.crlf {
            map.serialize_entry(octocode_runtime_base::response::numbered::CRLF, &true)?;
        }
        // Exact text states nothing: a minified page says so, an outline
        // names its view.
        match self.view {
            Some(ReadView::Compact) => map.serialize_entry("minified", &true)?,
            Some(ReadView::Symbols) => map.serialize_entry("view", &ReadView::Symbols)?,
            Some(ReadView::Content) | None => {}
        }
        opt(&mut map, "viewFallback", &self.view_fallback)?;
        opt(&mut map, "errorCode", &self.error_code)?;
        opt(&mut map, "error", &self.error)?;
        list(&mut map, "warnings", &self.warnings)?;
        list(&mut map, "hints", &self.hints)?;
        self.serialize_anchors(&mut map)?;
        if !self.continued {
            list(&mut map, "blocks", &self.blocks)?;
        }
        self.serialize_counters(&mut map)?;
        // Preserve the reader's pagination facts on every page.
        if let Some(page) = &self.pagination {
            map.serialize_entry(
                "pagination",
                &PaginationWire {
                    page,
                    // A later page states no `totalLines`: its total stands.
                    source_lines: self.read_wide(self.total_lines),
                    out_of_range: self.out_of_range,
                },
            )?;
        }
        opt(&mut map, "isPartial", &self.is_partial)?;
        list(&mut map, "partialReasons", &self.partial_reasons)?;
        opt(&mut map, "terminalLimit", &self.terminal_limit)?;
        let calls = octocode_runtime_base::response::result::serialize_calls(
            &self.next,
            serde_json::value::Serializer,
        )
        .map_err(serde::ser::Error::custom)?;
        for (channel, value) in calls.as_object().into_iter().flatten() {
            map.serialize_entry(channel, value)?;
        }
        map.end()
    }
}
