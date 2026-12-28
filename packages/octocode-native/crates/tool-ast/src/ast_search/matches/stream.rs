//! The pages of a match set. A content page lists one stream of matches in
//! walk order from its row offset (`rowOffset`), whichever files hold them,
//! as many as the response budget holds as published: each row with the
//! declaration it names ([`super::enclosing`]), a file's header on each page
//! its matches are on, page 1's census. A walk-order scan window ends at a
//! start of its pages as they are published ([`PageFill`]), so page 1
//! reads only the files it needs and every page it shows is full. Walking
//! the pages lists every match exactly once, whatever budget reads each
//! page. The file views (`files`, `countMatches`) page their files by page
//! number.
use super::enclosing::{At, Outline};
use super::groups::Built;
use super::query::MatchQuery;
use super::types::Group;
use octocode_runtime_base::response::pages::PageFacts;
use octocode_syntax::structural::MatchName;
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

/// A file view's row as its page publishes it: its flat entry's chars
/// (`Group::chars`), its directory as delivered, and its chars as a name in
/// that directory's folder group
/// ([`octocode_runtime_base::response::groups::group_rows`]).
pub(super) struct ListedFile {
    pub(super) flat: usize,
    pub(super) dir: String,
    pub(super) named: usize,
}

/// Each file view row of `groups` ([`ListedFile`]), its path as delivered.
pub(super) fn listed(groups: &[Group], row_paths: super::super::RowPaths<'_>) -> Vec<ListedFile> {
    use octocode_engine::json_size::string_body_units;
    groups
        .iter()
        .map(|group| {
            let delivered = row_paths.delivered(group.row["path"].as_str().unwrap_or_default());
            let (dir, name) = octocode_runtime_base::response::groups::split(&delivered);
            ListedFile {
                flat: group.chars,
                dir: dir.to_owned(),
                named: group
                    .chars
                    .saturating_sub(string_body_units(&delivered))
                    .saturating_add(string_body_units(name)),
            }
        })
        .collect()
}

/// How a file view groups its page's files by directory: by directory in
/// path order (the order only names them), in runs over the match-count
/// rank, as localSearch's file views do.
pub(super) fn listed_order(q: MatchQuery<'_>) -> octocode_runtime_base::response::groups::Order {
    use octocode_runtime_base::response::groups::Order;
    if q.sort() == Some("matchCount") {
        Order::Runs
    } else {
        Order::Merged
    }
}

/// What a file view's page publishes so far: its entries flat, or grouped
/// by directory where that is shorter.
struct ListedCost<'a> {
    order: octocode_runtime_base::response::groups::Order,
    flat: usize,
    grouped: usize,
    seen: std::collections::HashSet<&'a str>,
    last: Option<&'a str>,
}

impl<'a> ListedCost<'a> {
    fn new(order: octocode_runtime_base::response::groups::Order) -> Self {
        Self {
            order,
            flat: 0,
            grouped: 0,
            seen: std::collections::HashSet::new(),
            last: None,
        }
    }

    /// The page's chars with `entry` added.
    fn add(&mut self, entry: &'a ListedFile) -> usize {
        use octocode_runtime_base::response::groups::{Order, folder_header_chars};
        self.flat = self.flat.saturating_add(entry.flat);
        let opens = match self.order {
            Order::Merged => self.seen.insert(&entry.dir),
            Order::Runs => self.last != Some(entry.dir.as_str()),
        };
        if opens {
            // The header's comma is the one its last member carries.
            self.grouped = self
                .grouped
                .saturating_add(folder_header_chars(&entry.dir).saturating_sub(1));
        }
        self.last = Some(&entry.dir);
        self.grouped = self.grouped.saturating_add(entry.named);
        self.flat.min(self.grouped)
    }
}

/// The files of `listed` one page lists from `start`: the most whose page,
/// as published ([`ListedCost`]) with `census` beside it, fits `budget`, at
/// most `limit`; at least one, so a walk always moves.
fn fill_listed(
    listed: &[ListedFile],
    start: usize,
    (limit, budget, census): (usize, usize, usize),
    order: octocode_runtime_base::response::groups::Order,
) -> Range<usize> {
    let mut cost = ListedCost::new(order);
    let mut end = start;
    while let Some(entry) = listed.get(end) {
        let used = cost.add(entry).saturating_add(census);
        if end > start && (end - start >= limit || used > budget) {
            break;
        }
        end += 1;
    }
    start..end
}

/// The file views' page from `q`'s row offset (the walk's; this window's
/// files follow the `before` files the windows before it listed): the files
/// whose page, as published (flat, or grouped by directory where that is
/// shorter), fills `budget` from there, at most `limit` on page 1. A
/// window's first page also carries the scan's census (`census`
/// characters). A page past the last is empty and flagged out of range.
pub(super) fn file_page(
    q: MatchQuery<'_>,
    listed: &[ListedFile],
    (budget, census, before): (usize, usize, u64),
) -> StreamPage {
    let budget = budget.max(1);
    let local = usize::try_from(q.row_offset().saturating_sub(before)).unwrap_or(usize::MAX);
    let census = if q.continues() { 0 } else { census };
    let order = listed_order(q);
    let limit = page_limit(q);
    let cut = |start: usize, limit: usize| {
        let census = if start == 0 { census } else { 0 };
        fill_listed(listed, start, (limit, budget, census), order)
    };
    let window = if local < listed.len() {
        cut(local, limit)
    } else {
        listed.len()..listed.len()
    };
    let mut pages = 0;
    let mut at = 0;
    while at < listed.len() {
        at = cut(at, if at == 0 { limit } else { usize::MAX }).end;
        pages += 1;
    }
    let offset = before.saturating_add(window.start as u64);
    let walked = before.saturating_add(listed.len() as u64);
    let length = window.len() as u64;
    let more = offset.saturating_add(length) < walked;
    let facts = PageFacts::open(
        usize::try_from(offset).unwrap_or(usize::MAX),
        window.len(),
        more,
    )
    .with_unit("files")
    .with_total(usize::try_from(walked).unwrap_or(usize::MAX))
    .out_of_range(local >= listed.len() && !listed.is_empty());
    StreamPage {
        // A file over the budget takes a page alone, which the response
        // pager splits into row parts.
        // Only a page's first file can outgrow it ([`fill_listed`]).
        oversized: listed
            .get(window.start)
            .filter(|_| !window.is_empty())
            .is_some_and(|first| {
                let census = if window.start == 0 { census } else { 0 };
                first.flat.saturating_add(census) > budget
            }),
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
/// each match charged what its published page adds for it: its price, the
/// column and `enclosing` tag it states and the declaration it names the
/// first time the page lists it ([`MatchName`]), and its file's header on
/// each page its matches are on, as [`cut_content`] charges them. It says
/// where the scan's window may end ([`PageFill`]); the published pages end
/// at the same starts.
struct PriceCut {
    limit: usize,
    budget: usize,
    /// Each page past the first: its first match.
    starts: Vec<Place>,
    used: usize,
    count: usize,
    /// The file the open page's last match is in, and the declarations
    /// the page lists of it so far.
    open: Option<(usize, Listed)>,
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

    /// What match `name` of file `file`, of `size`, whose file's header is
    /// `header`, adds to the open page.
    fn cost(&self, file: usize, header: usize, size: usize, name: MatchName) -> usize {
        let listed = self
            .open
            .as_ref()
            .filter(|(open, _)| *open == file)
            .map(|(_, listed)| listed);
        let header = if listed.is_some() { 0 } else { header };
        let named = name.owner.map_or(0, |owner| {
            Listed::cost(
                listed.map_or(&[][..], |listed| &listed.0),
                owner,
                name.listed,
            )
        });
        size.saturating_add(header)
            .saturating_add(named)
            .saturating_add(name.column as usize)
    }

    /// Match `index` of file `file`, of `size` and `name`, whose file's
    /// header is `header`.
    fn push(&mut self, (file, index): Place, header: usize, size: usize, name: MatchName) {
        let mut cost = self.cost(file, header, size, name);
        if self.count > 0
            && (self.count >= self.limit || self.used.saturating_add(cost) > self.budget)
        {
            self.starts.push((file, index));
            (self.used, self.count, self.open) = (0, 0, None);
            cost = self.cost(file, header, size, name);
        }
        self.used = self.used.saturating_add(cost);
        self.count += 1;
        let listed = match self.open.take() {
            Some((open, listed)) if open == file => listed,
            _ => Listed::default(),
        };
        let (_, listed) = self.open.insert((file, listed));
        if let Some(owner) = name.owner {
            listed.note(owner);
        }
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

/// What fills a walk-order content window's pages, as they are published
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
    /// candidate: its header and each match's size and name (the window's
    /// first file from its carry on).
    pub(super) fn add(
        &mut self,
        position: usize,
        header: usize,
        matches: impl IntoIterator<Item = (usize, MatchName)>,
    ) {
        let from = if position == 0 { self.carry } else { 0 };
        let file = self.positions.len();
        for (index, (size, name)) in matches.into_iter().enumerate().skip(from) {
            let size = size.saturating_add(std::mem::take(&mut self.reserve));
            self.cut.push((file, index), header, size, name);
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
            let column = file.rows.as_ref().map_or(0, |rows| {
                super::groups::column_chars(rows, index, &file.view)
            });
            let cost = group.sizes[index]
                .saturating_add(names)
                .saturating_add(column)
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

/// The declarations one file lists on a page so far, by outline index.
#[derive(Default)]
struct Listed(Vec<usize>);

impl Listed {
    /// What a row in declaration `owner` (listing it takes `listed` chars)
    /// adds as published beside the declarations `known` already listed:
    /// its `enclosing` tag (` (in N)`, [`super::enclosing::NAMED_ROW_CHARS`]
    /// at one digit), and the declaration when it is not listed yet.
    fn cost(known: &[usize], owner: u32, listed: u32) -> usize {
        let owner = owner as usize;
        let (index, added) = match known.iter().position(|known| *known == owner) {
            Some(index) => (index, 0),
            None => (known.len(), listed as usize),
        };
        added + super::enclosing::NAMED_ROW_CHARS - 1 + index.to_string().len()
    }

    /// List declaration `owner`, once.
    fn note(&mut self, owner: u32) {
        let owner = owner as usize;
        if !self.0.contains(&owner) {
            self.0.push(owner);
        }
    }

    /// What the row starting at `place` adds as published ([`Self::cost`]),
    /// listing its declaration.
    fn add(&mut self, outline: &Outline, place: At) -> usize {
        let Some(owner) = outline.owner_at(place) else {
            return 0;
        };
        let owner = octocode_engine::num::saturating_u32(owner);
        let listed = octocode_engine::num::saturating_u32(outline.listed_chars(owner as usize));
        let cost = Self::cost(&self.0, owner, listed);
        self.note(owner);
        cost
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
