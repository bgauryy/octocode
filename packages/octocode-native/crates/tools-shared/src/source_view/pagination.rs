use super::extraction::line_count;
use super::types::*;
use octocode_contract_types::{LocalFetchQuery, ReadProgressUnit};

pub mod long_lines;
mod source_lines;
pub(super) use long_lines::LongLines;
#[cfg(any(test, feature = "test-support"))]
pub use long_lines::placed_pieces;
pub use long_lines::{LineWalk, gap_marker, join_window};
use long_lines::{MatchFirst, filled_page, oversized_line_end};
pub(super) use source_lines::SourceLines;

pub struct Page {
    pub text: String,
    pub pagination: Pagination,
    pub view_lines: (usize, usize),
    /// The requested offset is at or past the end of a non-empty view (or any
    /// positive offset into an empty one): the page is empty by construction,
    /// not because the view ended here.
    pub out_of_range: bool,
    /// A byte page that shows the last match window of a line too long for
    /// one page ([`long_lines::MatchFirst`]): the rest of that line is an
    /// optional read of the whole line, not a page of this read, which goes
    /// on with the view's next line.
    pub rest_of_line: bool,
    /// A byte page whose text opens inside a source line: its first byte is
    /// not that line's first, so its first row continues the line (the
    /// row's `continuesLine`) and carries no gutter.
    pub opens_inside: bool,
}

/// Bytes one line page may hold when the caller has no response window to
/// size it from, and a byte page's default size; a single line longer than
/// the line page is read in byte pages. The one owner of this default for
/// every reader that pages like localFetch.
pub const LINE_PAGE_BYTES: usize = 16_384;

/// How much a line page holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LineBudget {
    /// Response characters the page's lines take at most as they publish
    /// ([`LineBudget::rendered`]).
    pub(super) fill: usize,
    /// The room for a byte page of a long line.
    pub(super) line: usize,
    /// How the response numbers the page's lines.
    pub(super) numbers: Numbers,
}

/// How the response publishes a page's lines
/// ([`octocode_runtime_base::response::numbered`]), so a page is counted in
/// the unit the response page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Numbers {
    /// A view that carries its own gutter, or none: each line publishes as
    /// its text.
    Verbatim,
    /// Raw source lines the response numbers: each line behind its own
    /// number's gutter, a window separator as one `--` line.
    Source,
    /// Raw lines of a window of a longer source, numbered with the source's
    /// lines, which the window does not know: each behind the widest gutter
    /// a source of this many lines has, a separator as one `--` line.
    Widest(usize),
}

/// Where a view's text sits in the view it was cut from: a streamed window
/// holds part of a larger view, and a line it starts or ends inside is longer
/// than the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Edges {
    /// Bytes of the text's first line before its first byte.
    pub(super) lead: usize,
    /// The view goes on past the text's last byte.
    pub(super) more: bool,
}

impl Edges {
    /// A view held whole.
    pub(super) const WHOLE: Self = Self {
        lead: 0,
        more: false,
    };
}

/// The characters a line's gutter (`<line>:`, [`numbered::gutter_units`])
/// takes at most in a source of `total_lines` lines.
///
/// [`numbered::gutter_units`]: octocode_runtime_base::response::numbered::gutter_units
pub fn gutter_chars(total_lines: usize) -> usize {
    octocode_runtime_base::response::numbered::gutter_units(
        u64::try_from(total_lines.max(1)).unwrap_or(u64::MAX),
    )
}

impl LineBudget {
    /// Response chars view line `index` (from 0), `line`, takes as the
    /// response publishes it: its JSON text (escapes, UTF-16) behind the
    /// gutter of its own source line ([`numbered::row_units`]), or one `--`
    /// line for a window separator ([`numbered::gap_units`]).
    ///
    /// [`numbered::row_units`]: octocode_runtime_base::response::numbered::row_units
    /// [`numbered::gap_units`]: octocode_runtime_base::response::numbered::gap_units
    pub(super) fn rendered(self, gaps: Gaps<'_>, index: usize, line: &str) -> usize {
        use octocode_runtime_base::response::numbered;
        let text = || octocode_engine::json_size::string_body_units(line);
        match self.numbers {
            Numbers::Verbatim => text(),
            _ if gaps.is(index, line) => numbered::gap_units(),
            Numbers::Source => numbered::row_units(gaps.source_line(index), line),
            Numbers::Widest(gutter) => text() + gutter,
        }
    }

    /// Response chars the gutter of view line `index` (from 0) takes.
    pub(super) fn gutter(self, gaps: Gaps<'_>, index: usize) -> usize {
        match self.numbers {
            Numbers::Verbatim => 0,
            Numbers::Source => {
                octocode_runtime_base::response::numbered::row_units(gaps.source_line(index), "")
            }
            Numbers::Widest(gutter) => gutter,
        }
    }

    /// Whether a view line of `bytes` bytes (its line break included) is too
    /// long for a line page: a read of it pages that line in bytes.
    pub(super) fn too_long(self, bytes: usize) -> bool {
        bytes > longest_line(self.line)
    }

    /// Whether a read of `view` pages one of its lines in bytes
    /// ([`Self::too_long`]).
    pub(super) fn pages_bytes(self, view: &str) -> bool {
        let mut start = 0;
        memchr::memchr_iter(b'\n', view.as_bytes())
            .map(|at| at + 1)
            .chain(std::iter::once(view.len()))
            .any(|end| {
                let long = self.too_long(end - start);
                start = end;
                long
            })
    }

    /// Response chars of `lines`, whole view lines starting at view line
    /// `first` (from 0), as the response publishes them.
    pub(super) fn rendered_lines(self, gaps: Gaps<'_>, first: usize, lines: &str) -> usize {
        lines
            .split_inclusive('\n')
            .enumerate()
            .map(|(at, line)| self.rendered(gaps, first + at, line))
            .sum()
    }
}

#[cfg(test)]
impl LineBudget {
    /// A page of at most `bytes` bytes, whose lines may each be as long.
    pub(super) fn bytes(bytes: usize) -> Self {
        Self {
            fill: bytes,
            line: bytes,
            numbers: Numbers::Verbatim,
        }
    }
}

/// The byte length above which a line can have its own byte walk.
/// Shorter lines keep their source gutters and page as whole lines; the
/// response pager can split their text. A match-centered page gets this
/// much room for its hit. Ordinary byte windows use the caller's budget.
pub const MIN_BYTE_PAGE: usize = 4_096;

/// The longest view line (its line break included) a line page shows whole
/// under a line budget of `line` bytes ([`line_page_bytes`]): a read of a
/// longer one pages that line in bytes.
pub fn longest_line(line: usize) -> usize {
    line.max(MIN_BYTE_PAGE)
}

/// The bytes a line page holds under the response `window` a read is served
/// in: [`LINE_PAGE_BYTES`] without one. Byte windows of a long line fit this
/// budget.
pub fn line_page_bytes(window: Option<usize>) -> usize {
    window.map_or(LINE_PAGE_BYTES, |window| {
        octocode_runtime_base::response::page_windows::page_budget(Some(window))
    })
}

/// A page of hit windows: what the response `window` sets, and never less
/// than a long line's length ([`MIN_BYTE_PAGE`]), so each hit's window shows
/// whole on one page.
pub fn hit_page_room(window: Option<usize>) -> usize {
    line_page_bytes(window).max(MIN_BYTE_PAGE)
}

/// How many of a source's last lines one line page of `page` response chars
/// holds as the response publishes them (each behind its own line number's
/// gutter), at least one: the lines a read of the source's last page asks
/// for. `tail` is the source's end (its whole text, or at least its last
/// `page + 1` bytes), `total_lines` its line count.
pub fn tail_page_lines(tail: &[u8], total_lines: usize, page: usize) -> usize {
    let body = tail.strip_suffix(b"\n").unwrap_or(tail);
    let mut used = 0;
    let mut lines = 0;
    for (line, text) in (1..=total_lines)
        .rev()
        .zip(body.rsplit(|byte| *byte == b'\n'))
    {
        used += octocode_runtime_base::response::numbered::row_units(
            u64::try_from(line).unwrap_or(u64::MAX),
            &format!("{}\n", String::from_utf8_lossy(text)),
        );
        if used > page && lines > 0 {
            break;
        }
        lines += 1;
    }
    lines.max(1).min(total_lines.max(1))
}

/// Which view lines are separators between windows, not source rows.
#[derive(Clone, Copy, Debug)]
pub(super) enum Gaps<'a> {
    /// A view whose every row carries its gutter (`N:`: compact, an
    /// outline): a line that reads as a separator is one.
    ByText,
    /// Raw source lines, one view line per entry (the content view): a
    /// separator is where the read put one ([`OMISSION_LINE`] entries), so
    /// a source line that reads like one (`--`) is a row. No entries: a
    /// whole read, which holds no separator.
    ///
    /// [`OMISSION_LINE`]: super::extraction::OMISSION_LINE
    At(&'a [usize]),
}

impl Gaps<'_> {
    /// Whether view line `index` (from 0), `line`, is a separator.
    pub(super) fn is(self, index: usize, line: &str) -> bool {
        match self {
            Self::ByText => octocode_runtime_base::response::numbered::is_separator(line),
            Self::At(lines) => lines.get(index) == Some(&super::extraction::OMISSION_LINE),
        }
    }

    /// The 1-based source line view line `index` (from 0) of raw source
    /// lines shows: the read's entry for it, or, in a whole read (no
    /// entries), the line at its own place.
    pub(super) fn source_line(self, index: usize) -> u64 {
        let line = match self {
            Self::At(lines) => lines.get(index).copied(),
            Self::ByText => None,
        };
        u64::try_from(line.unwrap_or(index + 1)).unwrap_or(u64::MAX)
    }
}

/// The page of `content` that `q` asks for, with a line page of at most
/// `budget`. With `source`, a
/// line window counts raw source lines from private read progress.
/// The page shows the view lines inside that window, and the
/// pagination states the raw span it covers, so the pages reach every
/// source line exactly once whatever the view dropped.
pub(super) fn page_within(
    content: &str,
    q: &LocalFetchQuery,
    budget: LineBudget,
    source: Option<&SourceLines>,
    long_lines: Option<LongLines<'_>>,
    edges: Edges,
    gaps: Gaps<'_>,
) -> Page {
    let Some(source) = source else {
        let page = view_page(content, q, budget, long_lines, edges, gaps);
        // A byte page's hand-back to line paging counts rows, as line pages do.
        return match local_fetch_query::unit(q) {
            ReadProgressUnit::Bytes => in_rows(page, content, gaps),
            ReadProgressUnit::Lines => page,
        };
    };
    if local_fetch_query::unit(q) == ReadProgressUnit::Lines {
        return raw_line_page(content, q, budget, source);
    }
    // A direct byte page names physical view lines. Translate only at
    // the handoff to line paging, skipping separators before mapping the
    // next kept row to the raw selection.
    let mut page = view_page(content, q, budget, None, edges, Gaps::ByText);
    page.pagination.resume_line = page
        .pagination
        .resume_line
        .map(|line| source.raw_offset(rows_before(content, line, Gaps::ByText)));
    page
}

/// A line page over raw source lines (see [`page_within`]): the view page
/// of the view lines whose source lines fall in the requested raw window,
/// restated as the raw span from the requested offset to the next unshown
/// view line's source line (or the source end).
fn raw_line_page(
    content: &str,
    q: &LocalFetchQuery,
    budget: LineBudget,
    source: &SourceLines,
) -> Page {
    let offset = local_fetch_query::offset(q).unwrap_or(0);
    let window = local_fetch_query::line_limit(q);
    let lines = &source.lines;
    // View lines with source line <= raw offset are before the page.
    let first = lines.partition_point(|line| *line <= offset);
    let inside = lines.partition_point(|line| *line <= offset.saturating_add(window));
    // A raw window holding no kept line still shows the next kept one, so
    // every page advances.
    let count = inside
        .saturating_sub(first)
        .max(usize::from(first < lines.len()));
    let mut view_q = q.clone();
    local_fetch_query::set_progress(
        &mut view_q,
        Some(octocode_contract_types::ReadProgress {
            unit: ReadProgressUnit::Lines,
            offset: wire_count(first),
        }),
    );
    let mut page = view_page_limited(
        content,
        &view_q,
        budget,
        count.max(1),
        None,
        Edges::WHOLE,
        Gaps::ByText,
    );
    page.out_of_range = offset > 0 && offset >= source.total;
    let pagination = &mut page.pagination;
    if pagination.unit == ReadProgressUnit::Bytes {
        // One oversized view line pages by view bytes; line paging resumes
        // at the raw line after it.
        pagination.resume_line = pagination.resume_line.map(|line| source.raw_offset(line));
        return page;
    }
    // view_lines includes separators for rendering. Progress counts only
    // the source rows that view_page_limited actually consumed.
    let end = first + pagination.length;
    let next = source.raw_offset(end).max(offset);
    let has_more = end < lines.len();
    *pagination = Pagination {
        unit: ReadProgressUnit::Lines,
        offset: offset.min(source.total),
        length: next.saturating_sub(offset.min(source.total)),
        window: next.saturating_sub(offset),
        total_lines: source.total,
        total_bytes: content.len(),
        has_more,
        next_offset: has_more.then_some(next),
        resume_line: None,
        placed: None,
        in_bytes: None,
    };
    page
}

/// A window of the view itself, in view lines or bytes.
fn view_page(
    content: &str,
    q: &LocalFetchQuery,
    budget: LineBudget,
    long_lines: Option<LongLines<'_>>,
    edges: Edges,
    gaps: Gaps<'_>,
) -> Page {
    view_page_limited(
        content,
        q,
        budget,
        local_fetch_query::line_limit(q),
        long_lines,
        edges,
        gaps,
    )
}

/// A window of the view, at most `limit` lines of it. A line too long for
/// one page is read in byte pages: from its first byte, or, when matches sit
/// in it, their windows first ([`MatchFirst`]); either way the required
/// continuations reach every byte of the line once.
fn view_page_limited(
    content: &str,
    q: &LocalFetchQuery,
    budget: LineBudget,
    limit: usize,
    long_lines: Option<LongLines<'_>>,
    edges: Edges,
    gaps: Gaps<'_>,
) -> Page {
    let kind = local_fetch_query::unit(q);
    let offset = local_fetch_query::offset(q).unwrap_or(0);
    match kind {
        ReadProgressUnit::Bytes => {
            let out_of_range = offset > 0 && offset >= content.len();
            // The reader refused an offset no window emits; a streamed
            // window's raw offset starts at its character's first byte.
            let offset = content.floor_char_boundary(offset.min(content.len()));
            // The text's first line started before the page: earlier in the
            // view, or before a streamed window's first byte.
            let opens_inside = match offset.checked_sub(1) {
                Some(before) => content.as_bytes().get(before) != Some(&b'\n'),
                None => edges.lead > 0,
            };
            let hit_room = budget.line.max(MIN_BYTE_PAGE);
            if !out_of_range
                && let Some(walk) = MatchFirst::of(content, long_lines, offset, hit_room)
            {
                return walk.page(content, offset, hit_room);
            }
            // The window that fits the room as serialized text, ending at
            // a line end when one fits, never inside a character, a CRLF
            // pair or a redaction marker.
            let mut chunk_size = budget.line.min(budget.fill);
            let mut end =
                octocode_runtime_base::response::cut::window_end(content, offset, chunk_size);
            // A match read keeps a line that fits a hit window whole. A
            // larger line with hits already took the match-first path.
            if local_fetch_query::has_matches(q) && !opens_inside && chunk_size < hit_room {
                let hit_end =
                    octocode_runtime_base::response::cut::window_end(content, offset, hit_room);
                if content
                    .get(offset..hit_end)
                    .is_some_and(|text| text.ends_with('\n'))
                    || (hit_end == content.len() && !edges.more)
                {
                    end = hit_end;
                    chunk_size = hit_room;
                }
            }
            let first = octocode_engine::text::line_containing(content, offset);
            let resume = oversized_line_end(content, first, offset, end, budget.line, edges);
            if let Some((line_end, _)) = resume {
                end = line_end;
            }
            let text = content.get(offset..end).unwrap_or("").to_owned();
            let last = first + line_count(&text).saturating_sub(1);
            let opens_inside = opens_inside && !text.is_empty();
            Page {
                text,
                pagination: Pagination {
                    unit: kind,
                    offset,
                    length: end - offset,
                    window: chunk_size,
                    total_lines: line_count(content),
                    total_bytes: content.len(),
                    has_more: end < content.len(),
                    next_offset: (end < content.len()).then_some(end),
                    resume_line: resume.map(|(_, line)| line),
                    placed: None,
                    in_bytes: None,
                },
                view_lines: (first, last),
                out_of_range,
                rest_of_line: false,
                opens_inside,
            }
        }
        ReadProgressUnit::Lines => {
            // Window separators are no rows: offsets, lengths and the total
            // count source rows, a page never starts or ends on a separator,
            // and `view_start` is the first view line the page holds.
            let total = content
                .split_inclusive('\n')
                .enumerate()
                .filter(|&(at, line)| !gaps.is(at, line))
                .count();
            let out_of_range = offset > 0 && offset >= total;
            let offset = offset.min(total);
            let requested_limit = limit;
            // Skip `offset` rows and the separators after them.
            let mut byte_offset = 0;
            let mut view_start = 0;
            let mut skipped = 0;
            for (at, line) in content.split_inclusive('\n').enumerate() {
                let separator = gaps.is(at, line);
                if skipped == offset && !separator {
                    break;
                }
                skipped += usize::from(!separator);
                byte_offset += line.len();
                view_start += 1;
            }
            // Only the page's own lines are cut: the longest run from the
            // offset within the requested count and the rendered fill, before
            // any line too long for a line page (it is read in byte pages).
            // The first line within the byte budget is taken even when it
            // renders over the fill: a line page of it alone, which the
            // response pager splits without loss, so short lines after it
            // keep paging by lines.
            let mut rendered = 0;
            let mut rows = 0;
            // View lines through the page's last row.
            let mut page = 0;
            // The page stopped at a line too long for a line page.
            let mut long = false;
            for (at, line) in content
                .get(byte_offset..)
                .unwrap_or("")
                .split_inclusive('\n')
                .enumerate()
            {
                let separator = gaps.is(view_start + at, line);
                if !separator && rows == requested_limit {
                    break;
                }
                rendered += budget.rendered(gaps, view_start + at, line);
                long = budget.too_long(line.len());
                if (at != 0 && rendered > budget.fill) || long {
                    break;
                }
                if !separator {
                    rows += 1;
                    page = at + 1;
                }
            }
            let end = offset + rows;
            if end == offset && offset < total {
                // Matches in the line lead its byte walk.
                let matched = MatchFirst::of(
                    content,
                    long_lines,
                    byte_offset,
                    budget.line.max(MIN_BYTE_PAGE),
                )
                .map(|walk| walk.first());
                let mut byte_query = q.clone();
                local_fetch_query::set_progress(
                    &mut byte_query,
                    Some(octocode_contract_types::ReadProgress {
                        unit: ReadProgressUnit::Bytes,
                        offset: wire_count(matched.unwrap_or(byte_offset)),
                    }),
                );
                let page = view_page(content, &byte_query, budget, long_lines, edges, gaps);
                return in_rows(
                    match matched {
                        Some(_) => page,
                        None => whole_line_page(page, view_start),
                    },
                    content,
                    gaps,
                );
            }
            let end_byte = advance_lines(content, byte_offset, page).unwrap_or(content.len());
            if long
                && !local_fetch_query::has_matches(q)
                && let Some(filled) = filled_page(
                    content,
                    byte_offset..end_byte,
                    (view_start, page),
                    budget,
                    long_lines,
                    gaps,
                )
            {
                return in_rows(filled, content, gaps);
            }
            let text = content.get(byte_offset..end_byte).unwrap_or("").to_owned();
            Page {
                text,
                pagination: Pagination {
                    unit: kind,
                    offset,
                    length: end - offset,
                    window: end.saturating_sub(offset),
                    total_lines: total,
                    total_bytes: content.len(),
                    has_more: end < total,
                    next_offset: (end < total).then_some(end),
                    resume_line: None,
                    placed: None,
                    in_bytes: None,
                },
                view_lines: (view_start + 1, view_start + page),
                out_of_range,
                rest_of_line: false,
                opens_inside: false,
            }
        }
    }
}

/// Source rows among the first `view_lines` lines of `content` (separators
/// between windows are no rows).
fn rows_before(content: &str, view_lines: usize, gaps: Gaps<'_>) -> usize {
    content
        .split_inclusive('\n')
        .take(view_lines)
        .enumerate()
        .filter(|&(at, line)| !gaps.is(at, line))
        .count()
}

/// A page a view-line fallback or a byte read produced, restated in source
/// rows when the view holds window separators: a line page's offsets,
/// lengths and total count rows, as every other line page of the view does,
/// and so does the line a byte page hands line paging back at.
fn in_rows(mut page: Page, content: &str, gaps: Gaps<'_>) -> Page {
    let pagination = &mut page.pagination;
    if !content
        .split_inclusive('\n')
        .enumerate()
        .any(|(at, line)| gaps.is(at, line))
    {
        return page;
    }
    if pagination.unit == ReadProgressUnit::Bytes {
        pagination.resume_line = pagination
            .resume_line
            .map(|line| rows_before(content, line, gaps));
        return page;
    }
    let start = rows_before(content, pagination.offset, gaps);
    let end = rows_before(content, pagination.offset + pagination.length, gaps);
    pagination.offset = start;
    pagination.length = end - start;
    pagination.window = pagination.length;
    pagination.total_lines = rows_before(content, usize::MAX, gaps);
    pagination.next_offset = pagination
        .next_offset
        .map(|next| rows_before(content, next, gaps));
    pagination.resume_line = pagination
        .resume_line
        .map(|line| rows_before(content, line, gaps));
    pagination.has_more = pagination
        .next_offset
        .is_some_and(|next| next < pagination.total_lines);
    page
}
/// A byte page a line read fell back to, restated as the line page it is
/// when it holds whole lines: it starts at line `offset` (0-based) and ends
/// at a line end (the oversized line's, or the view's). Its unit is then
/// the unit its continuation pages in. A page that ends inside a line stays
/// a byte page.
fn whole_line_page(mut page: Page, offset: usize) -> Page {
    let pagination = &page.pagination;
    let Some(next) = pagination.resume_line.or_else(|| {
        (!pagination.has_more && page.view_lines.0 == offset + 1).then_some(page.view_lines.1)
    }) else {
        return page;
    };
    let total = pagination.total_lines;
    page.pagination = Pagination {
        unit: ReadProgressUnit::Lines,
        offset,
        length: next - offset,
        window: next - offset,
        total_lines: total,
        total_bytes: pagination.total_bytes,
        has_more: next < total,
        next_offset: (next < total).then_some(next),
        resume_line: None,
        placed: None,
        in_bytes: None,
    };
    page
}

/// A line page of a read that pages a line of `view` in bytes
/// ([`LineBudget::pages_bytes`]) restated in the bytes that read's byte pages
/// state ([`Pagination::in_bytes`]): the view's own, which for a selection
/// are the bytes it selects. Every page of one read then states one unit and
/// one total, so its windows tile the body once whichever unit each page was
/// cut in. A byte page, a page with no text and a page past the end keep
/// their window.
pub(super) fn state_in_bytes(page: &mut Page, view: &str, budget: LineBudget) {
    if page.pagination.unit != ReadProgressUnit::Lines
        || page.out_of_range
        || page.text.is_empty()
        || !budget.pages_bytes(view)
    {
        return;
    }
    let (first, last) = page.view_lines;
    let Some(start) = advance_lines(view, 0, first.saturating_sub(1)) else {
        return;
    };
    let end = advance_lines(view, start, (last + 1).saturating_sub(first)).unwrap_or(view.len());
    page.pagination.in_bytes = Some(ByteWindow {
        offset: start,
        length: end - start,
        total: view.len(),
    });
}

/// The byte where the line `count` lines after the one starting at `at`
/// starts (the view's length after its last line), or `None` past that.
fn advance_lines(view: &str, mut at: usize, count: usize) -> Option<usize> {
    for _ in 0..count {
        let rest = view.get(at..)?;
        if rest.is_empty() {
            return None;
        }
        at = rest.find('\n').map_or(view.len(), |end| at + end + 1);
    }
    Some(at)
}

pub fn continuation(q: &LocalFetchQuery, p: &Pagination) -> Option<NextCalls> {
    p.next_offset.map(|offset| {
        let mut query = q.clone();
        let progress = p.resume_line.map_or(
            octocode_contract_types::ReadProgress {
                unit: p.unit,
                offset: wire_count(offset),
            },
            |line| octocode_contract_types::ReadProgress {
                unit: ReadProgressUnit::Lines,
                offset: wire_count(line),
            },
        );
        local_fetch_query::set_progress(&mut query, Some(progress));
        NextCalls {
            continue_window: Some(FetchCall::page(query)),
            read_bounded_lines: None,
            restart: None,
            ..NextCalls::default()
        }
    })
}
pub fn result_counts(s: &str) -> (usize, usize, usize) {
    (s.encode_utf16().count(), s.len(), line_count(s))
}

#[cfg(test)]
mod source_gap_tests;
#[cfg(test)]
mod tests;
