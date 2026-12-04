//! Page windows over a result set held whole: by a character budget (the
//! default, so a page fills the response window like localSearch and
//! structureSearch), ending sooner at a caller's `limit` rows. The budget
//! ([`page_budget`]) is the one page sizing owner: a default-layout page is
//! cut so the whole response row fits the runtime's automatic response window
//! (`auto_page_chars`); otherwise the response pager
//! splits the page into row parts and every page walk costs extra calls.
//!
//! The result set is the same on every page of a walk (a snapshot pins it),
//! so the cut is a pure function of the item sizes and the budget: page `n`
//! starts where page `n - 1` ended, every item lands on exactly one page, and
//! the page count is the same however the walk is entered.

use std::ops::Range;

use crate::response::pages::PageFacts;

/// How a result set is cut into pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paging {
    /// As many items as fit the character budget; at least one, so a walk
    /// always moves.
    Chars(usize),
    /// The caller's `limit`: a page ends at `rows` rows or at the `chars`
    /// budget, whichever comes first; at least one item.
    Rows { rows: usize, chars: usize },
}

impl Paging {
    /// The cut a request asks for: its `limit` rows within the budget, else
    /// the budget alone.
    pub fn of(limit: Option<usize>, budget: usize) -> Self {
        let chars = budget.max(1);
        limit.map_or(Self::Chars(chars), |rows| Self::Rows {
            rows: rows.max(1),
            chars,
        })
    }

    /// Every page's item range over `sizes` (each item's characters), each
    /// item one row.
    #[cfg(test)]
    pub(crate) fn windows(self, sizes: &[usize]) -> Vec<Range<usize>> {
        self.weighted_windows(sizes, None)
    }

    /// `Self::windows` where item `i` counts `rows[i]` rows against the
    /// row limit (a file entry holding several match rows). An item heavier
    /// than the limit still takes a page alone, so a walk always moves.
    pub(crate) fn weighted_windows(
        self,
        sizes: &[usize],
        rows: Option<&[usize]>,
    ) -> Vec<Range<usize>> {
        let (budget, limit) = match self {
            Self::Chars(budget) => (budget, usize::MAX),
            Self::Rows { rows, chars } => (chars, rows),
        };
        let weight = |index: usize| rows.and_then(|rows| rows.get(index)).copied().unwrap_or(1);
        let mut windows = Vec::new();
        let mut start = 0;
        while start < sizes.len() {
            let (mut used, mut counted, mut end) = (0usize, 0usize, start);
            while let Some(size) = sizes.get(end) {
                let row = weight(end);
                if end > start
                    && (used.saturating_add(*size) > budget || counted.saturating_add(row) > limit)
                {
                    break;
                }
                used = used.saturating_add(*size);
                counted = counted.saturating_add(row);
                end += 1;
            }
            windows.push(start..end);
            start = end;
        }
        windows
    }
}

/// Item range of count page `page` (1-based) over `total` items of `size`
/// each. A page past the end is the empty range at `total`; page 0 reads as
/// the first page and size 0 as one item, so no caller can underflow.
pub fn count_window(page: usize, size: usize, total: usize) -> Range<usize> {
    let size = size.max(1);
    let start = page
        .max(1)
        .saturating_sub(1)
        .saturating_mul(size)
        .min(total);
    start..start.saturating_add(size).min(total)
}

/// The window of 1-based `page` among cut `windows`; page 0 reads as the
/// first page, and a page past the last window is `None`.
pub(crate) fn nth_page(windows: &[Range<usize>], page: usize) -> Option<&Range<usize>> {
    windows.get(page.max(1) - 1)
}

/// One selected page of a held result set: where it sits, how many pages the
/// cut has and the facts its `pagination` block states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCut {
    /// The page's item range; empty at the end of the set for a page past it.
    pub range: Range<usize>,
    /// Pages in the cut; an empty set is one page.
    pub pages: usize,
    /// Whether a page follows this one.
    pub more: bool,
    /// The page's facts, flagged `outOfRange` for a page past the last one.
    pub facts: PageFacts,
}

/// Page `page` (1-based; 0 reads as the first) of the items `sizes` describe,
/// cut by `paging`: the one place a held result set is windowed, counted and
/// checked for a request past its end. A page past the last one (page 1 of an
/// empty set never is) is the empty range at the end and flagged out of
/// range, never clamped to the last page, which would repeat rows the caller
/// has.
pub fn select(paging: Paging, sizes: &[usize], page: usize) -> PageCut {
    select_weighted(paging, sizes, None, page)
}

/// [`select`] with each item counting `rows[i]` rows against the row limit
/// ([`Paging::weighted_windows`]).
pub(crate) fn select_weighted(
    paging: Paging,
    sizes: &[usize],
    rows: Option<&[usize]>,
    page: usize,
) -> PageCut {
    let total = sizes.len();
    let page = page.max(1);
    let windows = paging.weighted_windows(sizes, rows);
    let range = nth_page(&windows, page).cloned().unwrap_or(total..total);
    let pages = windows.len().max(1);
    let more = page < pages;
    // Page 1 of an empty set is the empty set itself, never past its end.
    let past_end = page > pages;
    let facts = PageFacts::open(range.start, range.len(), more)
        .with_total(total)
        .out_of_range(past_end);
    PageCut {
        range,
        pages,
        more,
        facts,
    }
}

/// Pages of `size` items over `total` items; an empty set is one page.
pub fn count_pages(total: usize, size: usize) -> usize {
    total.div_ceil(size.max(1)).max(1)
}

/// Characters one page of a row may spend on its items: the response window
/// less the row around them (a fixed skeleton charge, whatever the query).
pub fn page_budget(response_window: Option<usize>) -> usize {
    page_chars(response_window, ROW_SKELETON_CHARS)
}

/// A response window whose [`page_budget`] holds `chars` source characters
/// however they render: the window an internal reader passes when it keeps
/// every page it reads, so a selection within `chars` is one page (one read
/// of the source) instead of one default-sized page per read. A reader counts
/// a page's lines as they render, so each character is charged its widest
/// escape (`\u0000`) and each line, which holds one character at least, the
/// widest gutter (`<line>\t`) a line number has: the selection may sit at any
/// line of its source, however long.
pub fn window_holding(chars: usize) -> usize {
    const WIDEST_ESCAPE: usize = 6;
    let gutter = octocode_engine::json_size::decimal_digits(usize::MAX) + 2;
    chars
        .saturating_mul(WIDEST_ESCAPE + gutter)
        .saturating_add(ROW_SKELETON_CHARS)
}

/// The context a capture reads its source pages under: the call's deadline
/// and cancellation, with a reader window holding the capture's whole
/// budget. Every reader page reads, scans and digests the whole source, and
/// the capture keeps every page, so a page sized to the caller's response
/// share (a single long line: 16 KiB byte pages) cost one full source pass
/// per 16 KiB: 640 passes and 844 G instructions for a 10 MiB line.
pub fn reader_context(
    context: &crate::execution::ExecutionContext,
    max_chars: usize,
) -> crate::execution::ExecutionContext {
    crate::execution::ExecutionContext {
        response_window: Some(window_holding(max_chars)),
        ..context.clone()
    }
}

/// Fallback when a caller has no configured response window. Runtime calls
/// carry their window and reserve the surrounding row from that budget.
const FALLBACK_PAGE_CHARS: usize = 24_000;

/// Room for everything a response row holds besides its listed entries:
/// the envelope, stats, pagination, warnings, and the fixed text of row
/// continuations and handoffs.
pub const ROW_SKELETON_CHARS: usize = 2_000;

/// Response chars one row's own page fills as the response publishes it
/// (`response::read_share::published_row_chars`): the row's share of the
/// response page the dispatcher passes (`response_window`, the caller's
/// `responseChars` or the automatic page), else [`FALLBACK_PAGE_CHARS`]. A
/// page that continues by its row offset fits the window of the call that
/// reads it, so its continuation needs no window of its own.
pub fn row_window(response_window: Option<usize>) -> usize {
    response_window.unwrap_or(FALLBACK_PAGE_CHARS).max(1)
}

/// Chars a streamed page's entries may take. With a response window, the
/// page leaves room for the row around it (`reserve`); a tiny window
/// still gets half of itself, so a walk keeps moving (its pages then split
/// into row parts). Without one, pages take [`FALLBACK_PAGE_CHARS`].
pub fn page_chars(window: Option<usize>, reserve: usize) -> usize {
    match window {
        Some(window) => window.saturating_sub(reserve).max(window / 2).max(1),
        None => FALLBACK_PAGE_CHARS,
    }
}

#[cfg(test)]
mod tests;
