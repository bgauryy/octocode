//! The pages of a match set. A content page lists one stream of matches in
//! walk order from its row offset (`rowOffset`), whichever files hold them,
//! as many as the response budget holds as published: each row with the
//! declaration it names ([`super::enclosing`]), a file's header on each page
//! its matches are on, page 1's census. A walk-order scan window ends at a
//! start of its pages as the scan priced them ([`PageFill`]), so page 1
//! reads only the files it needs; a published page, which also lists the
//! declarations its rows name, ends there or before, and the window's next
//! page shows the rest. Walking the pages lists every match exactly once,
//! whatever budget reads each page. The file views (`files`,
//! `countMatches`) page their files by page number.
use super::enclosing::{At, Outline};
use super::groups::Built;
use super::query::MatchQuery;
use super::types::Group;
use octocode_runtime_base::response::pages::PageFacts;
use serde_json::{Map, Value};
use std::ops::Range;

/// The page a query asks for.
pub(super) struct StreamPage {
    /// Its files, as a range of every file's groups.
    pub(super) window: std::ops::Range<usize>,
    /// The file views' pages of the whole set (an empty set is one page);
    /// a content page counts none.
    pub(super) pages: usize,
    /// A page follows this one.
    pub(super) more: bool,
    /// A page outgrew the budget: the response pager splits it into row
    /// parts, so `pages` is not the number of calls the walk takes.
    pub(super) oversized: bool,
    /// Its pagination block.
    pub(super) pagination: Value,
    /// A content page: the walk's row offset its next page starts at.
    pub(super) next_row: Option<u64>,
}

impl StreamPage {
    /// This page as a later window's: its offset and total count on after
    /// the `before` rows the windows before it listed.
    pub(super) fn count_from(&mut self, before: u64) {
        let Some(block) = self.pagination.as_object_mut().filter(|_| before > 0) else {
            return;
        };
        for key in ["offset", "total"] {
            if let Some(count) = block.get(key).and_then(Value::as_u64) {
                block.insert(key.to_owned(), Value::from(count.saturating_add(before)));
            }
        }
    }
}

/// Page `q.page()` of the files `groups` hold (the file views). Page 1 also
/// carries the scan's census (`census` characters), so its first row is
/// charged it: page 1 with its census fits the window every later page
/// fills. A page past the last is empty and flagged out of range.
pub(super) fn file_page(
    q: MatchQuery<'_>,
    groups: &[Group],
    (budget, census): (usize, usize),
) -> StreamPage {
    let page = q.page().max(1) as usize;
    let budget = budget.max(1);
    let paging = octocode_runtime_base::response::page_windows::Paging::of(q.limit(), budget);
    let mut sizes = groups.iter().map(|group| group.chars).collect::<Vec<_>>();
    if let Some(first) = sizes.first_mut() {
        *first = first.saturating_add(census);
    }
    let cut = octocode_runtime_base::response::page_windows::select(paging, &sizes, page);
    StreamPage {
        window: cut.range,
        pages: cut.pages,
        more: cut.more,
        // A file over the budget takes a page alone, which the response
        // pager splits into row parts.
        oversized: sizes.iter().any(|size| *size > budget),
        pagination: cut.facts.with_unit("files").to_value(),
        next_row: None,
    }
}

/// A place in the stream: a file's group and a match in it.
type Place = (usize, usize);

/// The scan's own page cut, fed one match at a time in stream order: a page
/// closes before the match that would pass `limit` matches or the `budget`,
/// each match priced as the scan priced it and a file's header charged on
/// each page its matches are on. It says where the scan's window may end
/// ([`PageFill`]); a published page ([`cut_content`]) holds no more.
struct PriceCut {
    limit: usize,
    budget: usize,
    /// Each page past the first: its first match.
    starts: Vec<Place>,
    used: usize,
    count: usize,
    /// The file the open page's last match is in.
    open: Option<usize>,
}

impl PriceCut {
    fn new(limit: usize, budget: usize) -> Self {
        Self {
            limit,
            budget,
            starts: Vec::new(),
            used: 0,
            count: 0,
            open: None,
        }
    }

    /// Match `index` of file `file`, of `size`, whose file's header is
    /// `header`.
    fn push(&mut self, (file, index): Place, header: usize, size: usize) {
        let header_on = |open: Option<usize>| if open == Some(file) { 0 } else { header };
        if self.count > 0
            && (self.count >= self.limit
                || self.used.saturating_add(size + header_on(self.open)) > self.budget)
        {
            self.starts.push((file, index));
            (self.used, self.count, self.open) = (0, 0, None);
        }
        self.used = self.used.saturating_add(size + header_on(self.open));
        self.count += 1;
        self.open = Some(file);
    }
}

/// Where a window's stream lies in the matches its files hold: past the
/// `carry` matches of its first file the window before listed (when it
/// reads that file again), and up to the page start inside its last file
/// it ended at (`split`, [`octocode_syntax::structural::PagedWindow`]).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bounds {
    pub(super) carry: usize,
    pub(super) split: Option<usize>,
}

impl Bounds {
    /// The matches each file of `groups` holds in the stream.
    pub(super) fn spans(self, groups: &[Group]) -> Vec<Range<usize>> {
        let last = groups.len().saturating_sub(1);
        groups
            .iter()
            .enumerate()
            .map(|(file, group)| {
                let all = group.sizes.len();
                let start = if file == 0 { self.carry.min(all) } else { 0 };
                let end = match self.split {
                    Some(split) if file == last => split.clamp(start, all),
                    _ => all,
                };
                start..end
            })
            .collect()
    }

    /// The matches of `groups` the stream holds.
    pub(super) fn total(self, groups: &[Group]) -> usize {
        self.spans(groups).iter().map(ExactSizeIterator::len).sum()
    }
}

/// The match limit a content page holds (`limit`, else no count bound).
pub(super) fn page_limit(q: MatchQuery<'_>) -> usize {
    q.limit().map_or(usize::MAX, |limit| limit.max(1))
}

/// The characters a window that starts the scan reserves for the census its
/// page 1 carries. The census is known only after the scan, but the window
/// ends at a start of its pages: cutting them with a reserve keeps room for
/// it. A census past it ends page 1 sooner, and page 2 shows the rest of
/// the window.
pub(super) fn census_reserve(budget: usize) -> usize {
    budget / 8
}

/// What fills a walk-order content window's pages, as the scan priced them
/// ([`PriceCut`]). A scan in walk order lists its files in stream order, so
/// the files it evaluated so far say where its pages start: the scan can
/// end at one, and the files past it are another window's
/// ([`octocode_syntax::structural::PagedWindow`]).
pub(super) struct PageFill {
    cut: PriceCut,
    /// Characters the window's first match is charged for the census page 1
    /// will carry ([`census_reserve`]); spent once.
    reserve: usize,
    /// The matches of the window's first file the window before listed.
    carry: usize,
    /// Each added file's position from the window's first candidate.
    positions: Vec<usize>,
    /// The page starts already reported.
    reported: usize,
}

impl PageFill {
    pub(super) fn of(q: MatchQuery<'_>, budget: usize, carry: usize) -> Self {
        Self {
            cut: PriceCut::new(page_limit(q), budget.max(1)),
            reserve: if q.scan_offset() == 0 {
                census_reserve(budget)
            } else {
                0
            },
            carry,
            positions: Vec::new(),
            reported: 0,
        }
    }

    /// Add the next file with matches, at `position` from the window's first
    /// candidate: its header and its matches' sizes (the window's first file
    /// from its carry on).
    pub(super) fn add(
        &mut self,
        position: usize,
        header: usize,
        sizes: impl IntoIterator<Item = usize>,
    ) {
        let from = if position == 0 { self.carry } else { 0 };
        let file = self.positions.len();
        for (index, size) in sizes.into_iter().enumerate().skip(from) {
            let size = size.saturating_add(std::mem::take(&mut self.reserve));
            self.cut.push((file, index), header, size);
        }
        self.positions.push(position);
    }

    /// The page starts past page 1 the files added since the last call hold,
    /// as (position, match index).
    pub(super) fn new_starts(&mut self) -> Vec<(usize, usize)> {
        let starts = self.cut.starts[self.reported..]
            .iter()
            .map(|(file, index)| (self.positions[*file], *index))
            .collect();
        self.reported = self.cut.starts.len();
        starts
    }
}

/// Where the `local`-th match of a window's stream (`spans`: each file's
/// matches in it) lies: its file's group and its index there; `None` past
/// the last.
pub(super) fn locate(spans: &[Range<usize>], local: usize) -> Option<Place> {
    let mut left = local;
    for (file, span) in spans.iter().enumerate() {
        if left < span.len() {
            return Some((file, span.start + left));
        }
        left -= span.len();
    }
    None
}

/// The matches a content page may show from `start`, priced as the scan
/// priced them (each row without the declaration it names, which only adds):
/// the files the page can touch, through the last whose rows that price
/// reaches. The page's own cut ([`cut_content`]) ends no later.
pub(super) fn reach(
    groups: &[Group],
    spans: &[Range<usize>],
    start: Place,
    limit: usize,
    (budget, census): (usize, usize),
) -> Range<usize> {
    let mut used = census;
    let mut count = 0usize;
    for (file, (group, span)) in groups.iter().zip(spans).enumerate().skip(start.0) {
        let from = if file == start.0 { start.1 } else { span.start };
        used = used.saturating_add(group.chars);
        for size in &group.sizes[from..span.end] {
            used = used.saturating_add(*size);
            count += 1;
            if count > 1 && (count > limit || used > budget) {
                return start.0..file + 1;
            }
        }
    }
    start.0..groups.len()
}

/// The rows of `built` (the files of `groups`, which start at the page's
/// first file, each holding the stream's `spans`) a content page lists: the
/// most from row `first` of the first file, at most `limit`, whose
/// published size (each row's priced size, the `enclosing` it adds and each
/// declaration it lists the first time on this page, each file's header
/// once, and the `census` page 1 carries) fits `budget`; at least one, so a
/// walk always moves. Returns each touched file's slice and whether a page
/// spends more than the budget (one row alone outgrows it).
pub(super) fn cut_content(
    groups: &[Group],
    spans: &[Range<usize>],
    built: &[Built],
    first: usize,
    limit: usize,
    (budget, census): (usize, usize),
) -> (Vec<Range<usize>>, bool) {
    let mut used = census;
    let mut count = 0usize;
    let mut slices = Vec::new();
    for (at, ((group, span), file)) in groups.iter().zip(spans).zip(built).enumerate() {
        let from = if at == 0 { first } else { span.start };
        let mut listed = Listed::default();
        let mut end = from;
        for index in from..span.end {
            let names = file
                .outline
                .as_ref()
                .zip(row_start(file, index))
                .map_or(0, |(outline, place)| listed.add(outline, place));
            let header = if end == from { group.chars } else { 0 };
            let cost = group.sizes[index]
                .saturating_add(names)
                .saturating_add(header);
            if count > 0 && (count >= limit || used.saturating_add(cost) > budget) {
                if end > from {
                    slices.push(from..end);
                }
                return (slices, used > budget);
            }
            used = used.saturating_add(cost);
            count += 1;
            end = index + 1;
        }
        slices.push(from..end);
    }
    let oversized = used > budget;
    (slices, oversized)
}

/// Where a built file's `index`-th row starts; none for a file whose rows
/// did not finish.
fn row_start(file: &Built, index: usize) -> Option<At> {
    file.rows
        .as_ref()
        .ok()
        .and_then(|rows| rows.get(index))
        .map(|row| row.node.start)
}

/// The declarations one file lists on a page so far.
#[derive(Default)]
struct Listed(Vec<usize>);

impl Listed {
    /// What the row starting at `place` adds as published: its `enclosing`
    /// field and each declaration it names not listed yet on this page.
    fn add(&mut self, outline: &Outline, place: At) -> usize {
        let Some(chain) = outline.chain_at(place) else {
            return 0;
        };
        let mut added = 0usize;
        for &declaration in &chain {
            if !self.0.contains(&declaration) {
                self.0.push(declaration);
                added += outline.listed_chars(declaration);
            }
        }
        let index = chain
            .last()
            .and_then(|owner| self.0.iter().position(|known| known == owner))
            .unwrap_or_default();
        added + ",\"enclosing\":".len() + index.to_string().len()
    }
}

/// The pagination block of a content page from `offset` (the walk's), of
/// `length` rows, `total` in all, in the walk's terms.
pub(super) fn content_pagination(offset: u64, length: u64, total: u64) -> Value {
    let more = offset.saturating_add(length) < total;
    let facts = PageFacts::open(
        usize::try_from(offset).unwrap_or(usize::MAX),
        usize::try_from(length).unwrap_or(usize::MAX),
        more,
    )
    .with_unit("matches")
    .with_total(usize::try_from(total).unwrap_or(usize::MAX))
    .out_of_range(offset >= total && total > 0);
    match facts.to_value() {
        Value::Object(fields) => Value::Object(fields),
        _ => Value::Object(Map::new()),
    }
}

#[cfg(test)]
mod tests;
