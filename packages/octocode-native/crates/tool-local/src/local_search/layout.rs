//! Page layout: how a scan is cut into pages, what a
//! page costs, preserving each selected value whole.
use crate::local_search::local_search_query::View;

mod costs;
mod entries;
/// What a split file entry's `pagination` costs a page, as the cut charges it.
#[cfg(test)]
pub(in crate::local_search) use entries::pagination_chars_of;
mod stream;

use super::enclosing::KeyPaths;
use super::local_search_query;
#[cfg(test)]
pub(super) use costs::priced_on_this_thread;
pub(super) use costs::{FilePrice, NamePricing};
use costs::{Listed, PageCosts, RowName};
use entries::fits_whole;
#[cfg(test)]
use entries::listed_file_chars;
#[cfg(test)]
use entries::row_chars;
pub(super) use entries::{file_pagination, minified, row_chars_with_value};
use octocode_contract_types::LocalSearchQuery;
use octocode_engine::num::saturating_u32;
use octocode_engine::types::SearchContext;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
pub(super) use stream::PageRows;
use stream::{StreamCosts, stream_pages};

/// How a list or count view groups a page's files by directory: by
/// directory over a walk or a path sort (the order only names them), in
/// runs over a rank; `None` for any other view.
pub(super) fn listing_order(
    query: &LocalSearchQuery,
) -> Option<octocode_runtime_base::response::groups::Order> {
    use octocode_engine::types::SearchSort;
    use octocode_runtime_base::response::groups::Order;
    list_view(local_search_query::view(query)).then(|| match local_search_query::sort(query) {
        SearchSort::Traversal | SearchSort::Path => Order::Merged,
        _ => Order::Runs,
    })
}

/// Chars a list page's files take so far as the page publishes them: flat,
/// or grouped by directory where that is shorter
/// ([`octocode_runtime_base::response::groups::group_rows`]).
pub(super) struct ListedPrice {
    order: Option<octocode_runtime_base::response::groups::Order>,
    flat: usize,
    grouped: usize,
    seen: std::collections::HashSet<String>,
    last: Option<String>,
}

impl ListedPrice {
    pub(super) fn new(query: &LocalSearchQuery) -> Self {
        Self {
            order: listing_order(query),
            flat: 0,
            grouped: 0,
            seen: std::collections::HashSet::new(),
            last: None,
        }
    }

    /// The page's chars with `file` (as `costs` prices it in `view`) added.
    fn add(
        &mut self,
        costs: &PageCosts,
        file: &octocode_engine::types::TextSearchFile,
        view: View,
    ) -> usize {
        use octocode_runtime_base::response::groups::{Order, folder_header_chars, split};
        let shown = costs.shown_path(file);
        self.flat = self.flat.saturating_add(costs.listed(file, view, &shown));
        let Some(order) = self.order else {
            return self.flat;
        };
        let (dir, name) = split(&shown);
        // A grouped file is published as its name, with its counts.
        let grouped_item = costs.listed(file, view, name);
        let opens = match order {
            Order::Merged => self.seen.insert(dir.to_owned()),
            Order::Runs => self.last.as_deref() != Some(dir),
        };
        if opens {
            // The header's comma is the one its last member carries.
            self.grouped = self
                .grouped
                .saturating_add(folder_header_chars(dir).saturating_sub(1));
        }
        self.last = Some(dir.to_owned());
        self.grouped = self.grouped.saturating_add(grouped_item);
        self.flat.min(self.grouped)
    }
}

/// Whether a view lists paths (with counts) instead of match rows.
pub(super) fn list_view(view: View) -> bool {
    matches!(
        view,
        View::Files | View::FilesWithout | View::CountLines | View::CountMatches
    )
}

/// Where a page starts in the files it is cut from: a traversal stream's
/// ([`super::streamed`](super::executor::streamed)), or the window of a
/// ranked scan from the page's row offset on. The first file's rows (files,
/// on a list page) before `start_row` were shown by an earlier page, and
/// nothing shows whole while files lie past the window.
pub(super) struct Walking {
    pub(super) start_row: usize,
    /// No file lies past the files cut from.
    pub(super) ended: bool,
    /// Each file's rows in its whole file, by index, where the files cut
    /// from hold only some of them (a stored scan's frames); empty: every
    /// file is whole.
    pub(super) totals: Vec<usize>,
}

/// Prices one streamed file's enclosing names as a page cut does: the
/// file's [`FilePrice`], read and outlined when the stream commits it.
pub(super) type StreamPricer =
    Box<dyn FnMut(&octocode_engine::types::TextSearchFile) -> FilePrice + Send>;

/// The test a traversal stream ends by: `true` for the file that makes its
/// page overflow, so the page is full and the rows past it are the next
/// page's. It prices the page as the cut does: each file's path named from
/// the root, as the page shows it, each hit row's enclosing name by the
/// file's outline (`price`, called only for a file of an outlined language
/// with rows on this page, as the cut outlines its page's files), each
/// declaration once per file entry as the page lists it. A file that does
/// not fit whole ends the page inside it, so its per-file paging decides
/// nothing here. So the stream ends on
/// the file the cut ends in or before, and the next page searches only that
/// file again, not the files past the cut. Only text the redaction changes
/// or withholds after the walk prices otherwise. Files are given in walk
/// order; the first one's rows before `start_row` were shown by an earlier
/// page.
pub(super) fn page_fill(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    output_root: &std::path::Path,
    (budget, start_row): (usize, usize),
    mut price: StreamPricer,
) -> impl FnMut(&octocode_engine::types::TextSearchFile) -> bool + Send + use<> {
    let mut costs = PageCosts::new(query, paths, output_root);
    let view = local_search_query::view(query);
    let list = list_view(view);
    let (mut used, mut first) = (0usize, true);
    let mut listed = ListedPrice::new(query);
    move |file| {
        let skipped = if std::mem::take(&mut first) {
            start_row.min(file.matches.len())
        } else {
            0
        };
        let (chars, count) = if list {
            let total = listed.add(&costs, file, view);
            (total.saturating_sub(used), 1)
        } else {
            // The file whole: one that does not fit ends the page inside it,
            // where the cut charges its `pagination`.
            let rows = &file.matches[skipped..];
            (
                costs.file(file)
                    + costs.rows_from(file, skipped)
                    + streamed_names(&mut costs, &mut price, file, (skipped, rows)),
                rows.len().max(1),
            )
        };
        let past = used.saturating_add(chars) > budget;
        let overflows = past && (used > 0 || count > 1);
        used = used.saturating_add(chars);
        overflows
    }
}

/// What the enclosing names of `rows` (a streamed file's rows on its page)
/// add, priced by [`PageCosts::name`] from the file's outline as the cut
/// prices its page's files. A file the page shows no name for (another
/// view, no row, a language without an outline) is not read.
fn streamed_names(
    costs: &mut PageCosts,
    price: &mut StreamPricer,
    file: &octocode_engine::types::TextSearchFile,
    (skipped, rows): (usize, &[octocode_engine::types::TextSearchMatch]),
) -> usize {
    // The one file being priced, under a key no cut index takes.
    const PRICED: usize = usize::MAX;
    if !costs.shows_names
        || rows.is_empty()
        || !super::enclosing::outlined_language(std::path::Path::new(&file.path))
    {
        return 0;
    }
    costs.owners.insert(PRICED, price(file));
    // The file's entry on this page lists each declaration once.
    let mut listed = Listed::default();
    // A row that joins the one before it states no name.
    let chars = rows
        .iter()
        .enumerate()
        .filter(|(at, _)| *at == 0 || !costs.joins(file, skipped + at))
        .map(|(at, _)| listed.charge(costs.name(PRICED, file, skipped + at)))
        .sum();
    costs.owners.remove(&PRICED);
    chars
}

/// Whether the files given so far, each after the rows of it an earlier
/// page showed, hold a page at `budget`: their entries and rows, priced
/// without the names (which only add), pass the budget or reach `limit`
/// rows, so the page's cut ends inside them. A continuation of a stored
/// scan reads its files until they do ([`super::page_view::PageView::stored_window`]);
/// a file given in several frames, one after the other, is one entry.
pub(super) fn page_holds(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    output_root: &std::path::Path,
    budget: usize,
) -> impl FnMut(&octocode_engine::types::TextSearchFile, usize) -> bool + use<> {
    let costs = PageCosts::new(query, paths, output_root);
    let mut used = 0usize;
    let mut entry: Option<String> = None;
    move |file, shown| {
        if entry.as_deref() != Some(file.path.as_str()) {
            used = used.saturating_add(costs.file(file));
            entry = Some(file.path.clone());
        }
        for row in shown..file.matches.len() {
            let joined = row > shown && costs.joins(file, row);
            used = used.saturating_add(costs.row_at(file, row).saturating_sub(if joined {
                costs::JOINED_ROW_SAVES
            } else {
                0
            }));
            if used > budget {
                return true;
            }
        }
        used > budget
    }
}

/// A hit row's chars as a page publishes it, its enclosing name aside: what
/// a seekable scan sizes its frames by ([`super::page_view::encode_files`]).
pub(super) fn row_price(
    query: &LocalSearchQuery,
    paths: &PathPolicy,
    output_root: &std::path::Path,
) -> impl Fn(&octocode_engine::types::TextSearchMatch) -> usize + use<> {
    let costs = PageCosts::new(query, paths, output_root);
    move |row| costs.row(row)
}

/// What a streamed page says of the pages around it.
#[derive(Clone, Copy, Debug)]
pub(super) struct WalkPage {
    /// Rows remain after this page.
    pub(super) more: bool,
    /// An earlier page showed rows of this search.
    pub(super) continued: bool,
    /// What the pages before carried past their cut
    /// ([`super::executor::streamed::StreamFacts::carried`]).
    pub(super) carried: super::executor::streamed::Carried,
}

/// How one page is cut and shown.
pub(super) struct Layout {
    pub(super) list: bool,
    pub(super) shown: PageRows,
    /// Rows (files on list pages) remain after this page.
    pub(super) more: bool,
    /// What the pages walk: hit rows on default content pages (a file rides
    /// several), files on list pages.
    pub(super) total_items: u32,
    /// Where this page starts among `total_items`, from 0, and how many of
    /// them it holds.
    pub(super) offset: usize,
    pub(super) length: usize,
    /// What one hit row is: a matched line on content pages, an occurrence
    /// on matchOnly pages. Hit-row pagination states it as its `unit`.
    pub(super) row_unit: &'static str,
    pub(super) out_of_range: bool,
    /// Context windows of nearby rows merge into one block.
    pub(super) merge_context: Option<SearchContext>,
    /// The page is one of a traversal stream: its totals are floors while
    /// `more` rows remain ([`Self::walked`]).
    pub(super) walk: Option<WalkPage>,
}

/// The unit of one hit row: an occurrence on matchOnly pages, a matched line
/// (its occurrences on one row) otherwise.
pub(super) fn row_unit(match_only: bool) -> &'static str {
    if match_only { "matches" } else { "lines" }
}

impl Layout {
    /// Cut the page from `parsed`, the files from the page's start on
    /// (`walking`): as many rows as fit `page_budget` chars, the call's
    /// share of its response window, so pages follow the caller's
    /// `responseChars` and continue by offset whatever window the next call
    /// has. Rows that may all fit show whole: paging metadata and
    /// continuations would cost more than the rows they hide. A caller cap
    /// (`limit`) always wins. `pricing` prices the rows' enclosing names
    /// (see [`PageCosts::name`]), outlining only the files the cut must
    /// charge exactly: every file of a result that may fit whole, else
    /// those of the page and of the row that ends it (see [`Self::stream`]).
    /// The page's place among the scan's rows is set by [`Self::walked`]
    /// or [`Self::placed`].
    pub(super) fn cut(
        query: &LocalSearchQuery,
        paths: &PathPolicy,
        output_root: &std::path::Path,
        parsed: &mut octocode_engine::types::TextSearchResult,
        page_budget: usize,
        (pricing, walking): (&mut NamePricing<'_>, &Walking),
    ) -> Result<Self, ToolError> {
        let view = local_search_query::view(query);
        let list = list_view(view);
        let match_only = view == View::MatchOnly;
        let context = local_search_query::context(query);
        let mut costs = PageCosts::new(query, paths, output_root);
        costs.owners = pricing.priced.clone();
        let priced_names = costs.shows_names;
        let hits_total: usize = if list {
            0
        } else {
            parsed.files.iter().map(|file| file.matches.len()).sum()
        };
        // A name costs at least nothing: a result that does not fit whole
        // without its names never shows whole, and one that may is priced
        // whole (it is at most one page of files).
        let show_all =
            !list && walking.ended && fits_whole(&parsed.files, page_budget, &costs, true) && {
                if priced_names {
                    let all = (0..parsed.files.len()).collect::<Vec<_>>();
                    pricing.price(&parsed.files, all)?;
                    costs.owners = pricing.priced.clone();
                }
                fits_whole(&parsed.files, page_budget, &costs, false)
            };
        // A page shows rows as written, file after file.
        let (shown, rest) = if list {
            Self::list_stream(query, &parsed.files, page_budget, &costs, walking.start_row)
        } else {
            let pricing = priced_names.then_some(pricing);
            Self::stream(
                &parsed.files,
                show_all,
                page_budget,
                &mut costs,
                &KeyPaths::default(),
                pricing,
                (walking.start_row, &walking.totals),
            )?
        };
        let length = if list {
            shown.len()
        } else {
            shown_rows(&shown, &parsed.files)
        };
        let window_items = if list {
            parsed.files.len()
        } else {
            hits_total.saturating_sub(walking.start_row)
        };
        // Content views emit a resolved context window per match row; windows of
        // nearby rows overlap, so merge them into one block per run of lines.
        // matchOnly carries exact spans, so it has no windows. A multiline
        // row spanning several lines is numbered as its own block.
        let merge_context = (!list && !match_only && !context.is_empty()).then_some(context);
        Ok(Self {
            list,
            out_of_range: false,
            shown,
            more: rest || !walking.ended,
            total_items: saturating_u32(window_items),
            offset: 0,
            length,
            row_unit: row_unit(match_only),
            merge_context,
            walk: None,
        })
    }

    /// Price the verified document keys together with their hits. This cut
    /// only shrinks the original candidate page, so it needs no new outlines.
    pub(super) fn fit_keys(
        &mut self,
        scope: &super::verify::PageScope<
            '_,
            impl octocode_runtime_base::execution::cancel::CancellationCheck,
        >,
        files: &[octocode_engine::types::TextSearchFile],
        budget: usize,
        walking: &Walking,
        pricing: &NamePricing<'_>,
        keys: &KeyPaths,
    ) -> Result<(), ToolError> {
        let mut costs = PageCosts::new(scope.query, scope.paths, scope.output_root);
        costs.owners = pricing.priced.clone();
        let (shown, rest) = Self::stream(
            files,
            false,
            budget,
            &mut costs,
            keys,
            None,
            (walking.start_row, &walking.totals),
        )?;
        self.length = shown_rows(&shown, files);
        self.shown = shown;
        self.more = rest || !walking.ended;
        Ok(())
    }

    /// State that this page is one of a traversal stream: it starts after
    /// `offset` rows earlier pages showed, and `more` rows remain. Its
    /// totals count what the walk has shown so far, a floor while `more`.
    pub(super) fn walked(
        &mut self,
        offset: usize,
        more: bool,
        carried: super::executor::streamed::Carried,
    ) {
        self.walk = Some(WalkPage {
            more,
            continued: offset > 0,
            carried,
        });
        self.offset = offset;
        self.total_items = saturating_u32(offset + self.length);
        self.more = more;
        self.out_of_range = false;
    }

    /// State that this page of a ranked scan of `total` rows (files on a
    /// list page) starts at its row offset `offset`: rows remain past it
    /// unless the page reaches the end. An offset at or past the end of a
    /// scan with rows is out of range (a page past the last one).
    pub(super) fn placed(&mut self, offset: usize, total: usize) {
        self.offset = offset.min(total);
        self.total_items = saturating_u32(total);
        self.more = offset.saturating_add(self.length) < total;
        self.out_of_range = total > 0 && offset > 0 && offset >= total;
    }

    /// Default layout: the page is cut from one row stream by the response
    /// budget, so a walk never pages a hot file ten rows at a time. With
    /// `pricing`, the page is cut with the exact names of its rows and of
    /// the row that ends it: the files a cut with free names reaches are
    /// outlined; rows of every other file reserve. Each page prices its own
    /// files, so a later page fills as the first does. The page and whether
    /// rows of `files` remain past it.
    fn stream(
        files: &[octocode_engine::types::TextSearchFile],
        show_all: bool,
        page_budget: usize,
        costs: &mut PageCosts,
        keys: &KeyPaths,
        pricing: Option<&mut NamePricing<'_>>,
        (start, totals): (usize, &[usize]),
    ) -> Result<(PageRows, bool), ToolError> {
        // `free`: every reserved name costs nothing (see below).
        let cut = |costs: &PageCosts, free: bool| {
            stream_pages(
                files,
                usize::MAX,
                show_all,
                page_budget,
                StreamCosts {
                    file: &|file| costs.file(file) + keys.file_cost(file),
                    row: &|file, row| costs.row_at(file, row) + keys.row_cost(file, row),
                    joins: &|file, row| !keys.contains(&file.path) && costs.joins(file, row),
                    name: &|index, row| match costs.name(index, &files[index], row) {
                        RowName::Reserved if free => RowName::None,
                        name => name,
                    },
                    rows: &|index| {
                        totals
                            .get(index)
                            .copied()
                            .unwrap_or(files[index].matches.len())
                    },
                },
                Some(0),
                start,
            )
        };
        // Free reserved names make the page reach at least as far as the
        // exact cut, so pricing the files up to the row that ends it prices
        // every row that decides the exact page: the second round finds
        // nothing left to outline.
        if let Some(pricing) = pricing.filter(|_| !show_all) {
            loop {
                let pages = cut(costs, true);
                // The page's rows, and the row that opens the next page:
                // the one its cut stopped before.
                let deciding = pages
                    .iter()
                    .take(1)
                    .flatten()
                    .chain(pages.get(1).and_then(|next| next.first()))
                    .filter(|(_, rows)| !rows.is_empty())
                    .map(|(index, _)| *index)
                    .collect::<Vec<_>>();
                let before = pricing.priced.len();
                pricing.price(files, deciding)?;
                if pricing.priced.len() == before {
                    break;
                }
                costs.owners = pricing.priced.clone();
            }
        }
        let mut pages = cut(costs, false).into_iter();
        let shown = pages.next().unwrap_or_default();
        Ok((shown, pages.next().is_some()))
    }

    /// A list page: the files from `start` on that fit the budget (at least
    /// one), and whether files remain past them.
    fn list_stream(
        query: &LocalSearchQuery,
        files: &[octocode_engine::types::TextSearchFile],
        page_budget: usize,
        costs: &PageCosts,
        start: usize,
    ) -> (PageRows, bool) {
        let view = local_search_query::view(query);
        let start = start.min(files.len());
        let mut listed = ListedPrice::new(query);
        let mut end = start;
        while let Some(file) = files.get(end) {
            let used = listed.add(costs, file, view);
            if end > start && used > page_budget {
                break;
            }
            end += 1;
        }
        (
            (start..end).map(|index| (index, 0..0)).collect(),
            end < files.len(),
        )
    }
}

/// The hit rows `page` shows of `files`.
fn shown_rows(page: &PageRows, files: &[octocode_engine::types::TextSearchFile]) -> usize {
    page.iter()
        .map(|(index, rows)| {
            let total = files.get(*index).map_or(0, |file| file.matches.len());
            rows.end.min(total).saturating_sub(rows.start.min(total))
        })
        .sum()
}

#[cfg(test)]
mod tests;
