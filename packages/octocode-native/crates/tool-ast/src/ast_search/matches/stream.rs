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
    /// The file views: pages the whole set fills at this page's budget from
    /// its first file (an empty set is one page); a content page counts none.
    pub(super) pages: usize,
    /// A page follows this one.
    pub(super) more: bool,
    /// A page outgrew the budget: the response pager splits it into row
    /// parts, so `pages` is not the number of calls the walk takes.
    pub(super) oversized: bool,
    /// Its pagination block.
    pub(super) pagination: Value,
    /// The walk's row its next page starts at.
    pub(super) next_row: Option<u64>,
}

/// The files of `sizes` one page lists from `start`: the most whose sizes fit
/// `budget`, at most `limit`; at least one, so a walk always moves.
fn fill(sizes: &[usize], start: usize, limit: usize, budget: usize) -> Range<usize> {
    let mut used = 0usize;
    let mut end = start;
    while let Some(size) = sizes.get(end) {
        if end > start && (end - start >= limit || used.saturating_add(*size) > budget) {
            break;
        }
        used = used.saturating_add(*size);
        end += 1;
    }
    start..end
}

/// The file views' page from `q`'s row offset (the walk's; this window's
/// files follow the `before` files the windows before it listed): the files
/// that fill `budget` from there, at most `limit` on page 1. A window's
/// first page also carries the scan's census (`census` characters), charged
/// to its first file. A page past the last is empty and flagged out of
/// range.
pub(super) fn file_page(
    q: MatchQuery<'_>,
    groups: &[Group],
    (budget, census, before): (usize, usize, u64),
) -> StreamPage {
    let budget = budget.max(1);
    let local = usize::try_from(q.row_offset().saturating_sub(before)).unwrap_or(usize::MAX);
    let mut sizes = groups.iter().map(|group| group.chars).collect::<Vec<_>>();
    if let Some(first) = sizes.first_mut().filter(|_| !q.continues()) {
        *first = first.saturating_add(census);
    }
    let limit = page_limit(q);
    let window = if local < sizes.len() {
        fill(&sizes, local, limit, budget)
    } else {
        sizes.len()..sizes.len()
    };
    let mut pages = 0;
    let mut at = 0;
    while at < sizes.len() {
        at = fill(&sizes, at, if at == 0 { limit } else { usize::MAX }, budget).end;
        pages += 1;
    }
    let offset = before.saturating_add(window.start as u64);
    let walked = before.saturating_add(sizes.len() as u64);
    let length = window.len() as u64;
    let more = offset.saturating_add(length) < walked;
    let facts = PageFacts::open(
        usize::try_from(offset).unwrap_or(usize::MAX),
        window.len(),
        more,
    )
    .with_unit("files")
    .with_total(usize::try_from(walked).unwrap_or(usize::MAX))
    .out_of_range(local >= sizes.len() && !sizes.is_empty());
    StreamPage {
        // A file over the budget takes a page alone, which the response
        // pager splits into row parts.
        oversized: sizes[window.clone()].iter().any(|size| *size > budget),
        window,
        pages: pages.max(1),
        more,
        pagination: facts.to_value(),
        next_row: more.then(|| offset.saturating_add(length)),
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
                .view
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
    /// field and the declaration it sits in, when not listed yet on this
    /// page.
    fn add(&mut self, outline: &Outline, place: At) -> usize {
        let Some(owner) = outline.owner_at(place) else {
            return 0;
        };
        let (index, added) = match self.0.iter().position(|known| *known == owner) {
            Some(index) => (index, 0),
            None => {
                self.0.push(owner);
                (self.0.len() - 1, outline.listed_chars(owner))
            }
        };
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
