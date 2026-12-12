//! Default-layout pages cut from one row stream.

use super::costs::{Listed, RowName};
use super::entries::pagination_chars_of;

/// Serialized sizes a streamed page is cut by.
pub(super) struct StreamCosts<'a> {
    /// A file entry around its rows.
    pub(super) file: &'a dyn Fn(&octocode_engine::types::TextSearchFile) -> usize,
    /// One match row, by its file and rank.
    pub(super) row: &'a dyn Fn(&octocode_engine::types::TextSearchFile, usize) -> usize,
    /// Whether a row (by its file and rank) continues the block of the
    /// file's row before it when both are on one page: it then costs
    /// [`super::costs::JOINED_ROW_SAVES`] less and states no name.
    pub(super) joins: &'a dyn Fn(&octocode_engine::types::TextSearchFile, usize) -> bool,
    /// The enclosing name a row (by file index and rank) carries.
    pub(super) name: &'a dyn Fn(usize, usize) -> RowName<'a>,
    /// A file's rows (by file index) in its whole file, which its
    /// `pagination` counts: more than the slice holds when the files cut
    /// from hold only some of its rows.
    pub(super) rows: &'a dyn Fn(usize) -> usize,
}

/// Rows one page shows: (file index, rank-order row range), in page order.
pub(in crate::local_search) type PageRows = Vec<(usize, std::ops::Range<usize>)>;

/// Default-layout pages, cut from one row stream: each file's first
/// `per_file` ranked rows in file order, then every file's remaining rows.
/// Each page holds as much of the stream as fits `budget` serialized chars
/// (at least one row), counting a file's `pagination` whenever its later
/// rows may fall on a later page; however many files that is, every hit
/// row it shows is named. `whole` puts the entire result on one page. A file's
/// rows on one page are always one contiguous rank range, and its later
/// rows follow on later pages. With `through`, the cut stops after that
/// many pages, plus a page of the one entry that opens the next. The first
/// file's rows before `start` are not on any page: an
/// earlier page showed them.
pub(super) fn stream_pages(
    files: &[octocode_engine::types::TextSearchFile],
    per_file: usize,
    whole: bool,
    budget: usize,
    costs: StreamCosts<'_>,
    through: Option<usize>,
    start: usize,
) -> Vec<PageRows> {
    if whole {
        return vec![
            files
                .iter()
                .enumerate()
                .map(|(index, file)| {
                    let first = if index == 0 { start } else { 0 };
                    (index, first.min(file.matches.len())..file.matches.len())
                })
                .collect(),
        ];
    }
    let first = files.iter().enumerate().map(|(index, file)| {
        let first = if index == 0 { start } else { 0 };
        (
            index,
            first.min(file.matches.len())..file.matches.len().min(per_file),
        )
    });
    let rest = files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.matches.len() > per_file)
        .map(|(index, file)| (index, per_file..file.matches.len()));
    let mut pages: Vec<PageRows> = Vec::new();
    let mut page: PageRows = Vec::new();
    // When `per_file == usize::MAX` (the default stream layout), each file
    // visits in one contiguous run, so `page.last()` and `current_paged`
    // replace per-page HashMap/HashSet allocations across dense scans.
    let single_pass = per_file == usize::MAX;
    // Each file on the page and its entry's position (used only when `!single_pass`).
    let mut slot = std::collections::HashMap::<usize, usize>::new();
    // Files whose `pagination` this page already counts (used only when `!single_pass`).
    let mut paged = std::collections::HashSet::<usize>::new();
    let mut current_paged: Option<usize> = None;
    // The declarations each file entry on this page lists so far: a row
    // naming one its entry lists is charged only its index.
    let mut listed = std::collections::HashMap::<usize, Listed>::new();
    // Each file entry's own chars and its `pagination`'s, priced once: a
    // file rides several pages.
    let mut entries_chars = vec![None::<(usize, usize)>; files.len()];
    let mut used = 0usize;
    for (index, rows) in first.chain(rest) {
        let file = &files[index];
        let (file_chars, pagination) = *entries_chars[index]
            .get_or_insert_with(|| ((costs.file)(file), pagination_chars_of((costs.rows)(index))));
        // A row-less file still takes its place as one entry. The rows are
        // walked, not collected: a file's range can be millions of rows.
        let row_less = rows.is_empty();
        for row in std::iter::once(None)
            .take(usize::from(row_less))
            .chain(rows.map(Some))
        {
            let more_after = row.is_some_and(|row| row + 1 < file.matches.len());
            let own_name = row.map_or(RowName::None, |row| (costs.name)(index, row));
            let row_chars = row.map_or(0, |row| (costs.row)(file, row));
            // Whether the row continues its file's last row on the page.
            let joins = row.is_some_and(|row| (costs.joins)(file, row));
            let on_page_of = |page: &PageRows, slot: &std::collections::HashMap<usize, usize>| {
                if single_pass {
                    page.last().is_some_and(|(last, _)| *last == index)
                } else {
                    slot.contains_key(&index)
                }
            };
            // The row and, when it opens the file's entry on this page, the
            // entry: not its `pagination`, which [`completes`] decides.
            let base = |page: &PageRows,
                        slot: &std::collections::HashMap<usize, usize>,
                        listed: &std::collections::HashMap<usize, Listed>| {
                let on_page = on_page_of(page, slot);
                if joins && on_page {
                    return row_chars.saturating_sub(super::costs::JOINED_ROW_SAVES);
                }
                let names = match own_name {
                    RowName::Owned(..) | RowName::Shared(..) => listed.get(&index).map_or_else(
                        || Listed::default().chars(own_name),
                        |listed| listed.chars(own_name),
                    ),
                    name => Listed::default().chars(name),
                };
                row_chars + names + if on_page { 0 } else { file_chars }
            };
            // Whether every later row of the file fits this page after this
            // one, which then ends the file's entry here and states no
            // `pagination` for it. It sums those rows only until they pass
            // the page's room, so it reads at most a page of them.
            let completes = |used: usize, listed: &std::collections::HashMap<usize, Listed>| {
                let Some(row) = row else {
                    return true;
                };
                if per_file < file.matches.len() {
                    return false;
                }
                let mut names = listed.get(&index).cloned().unwrap_or_default();
                names.charge(own_name);
                let mut used = used;
                for later in row + 1..file.matches.len() {
                    // A later row on this page follows the one before it.
                    let added = if (costs.joins)(file, later) {
                        (costs.row)(file, later).saturating_sub(super::costs::JOINED_ROW_SAVES)
                    } else {
                        (costs.row)(file, later) + names.charge((costs.name)(index, later))
                    };
                    used = used.saturating_add(added);
                    if used > budget {
                        return false;
                    }
                }
                true
            };
            // What the row adds: its base, and its file's `pagination` the
            // first time the page holds a row of a file that goes on past
            // the page.
            let step_cost = |page: &PageRows,
                             current_paged: Option<usize>,
                             slot: &std::collections::HashMap<usize, usize>,
                             paged: &std::collections::HashSet<usize>,
                             listed: &std::collections::HashMap<usize, Listed>,
                             used: usize| {
                let settled = if single_pass {
                    current_paged == Some(index)
                } else {
                    paged.contains(&index)
                };
                let base = base(page, slot, listed);
                if !more_after || settled || completes(used + base, listed) {
                    base
                } else {
                    base + pagination
                }
            };
            let added = step_cost(&page, current_paged, &slot, &paged, &listed, used);
            let over_budget = used + added > budget;
            let mut flushed = false;
            if !page.is_empty() && over_budget {
                flushed = true;
                pages.push(std::mem::take(&mut page));
                if through.is_some_and(|through| pages.len() > through) {
                    // The entry that opens the next page, alone.
                    let span = row.map_or(0..0, |row| row..row + 1);
                    pages.push(vec![(index, span)]);
                    return pages;
                }
                if single_pass {
                    current_paged = None;
                } else {
                    slot.clear();
                    paged.clear();
                }
                listed.clear();
                used = 0;
            }
            // The row's cost on a new page is its cost there; otherwise the
            // one just priced.
            used += if flushed {
                step_cost(&page, current_paged, &slot, &paged, &listed, used)
            } else {
                added
            };
            // The name the row states where it landed: none when it joins
            // its file's last row on the page.
            let joined = joins && on_page_of(&page, &slot);
            if let RowName::Owned(..) | RowName::Shared(..) = own_name
                && !joined
            {
                listed.entry(index).or_default().charge(own_name);
            }
            if more_after {
                if single_pass {
                    current_paged = Some(index);
                } else {
                    paged.insert(index);
                }
            }
            let span = row.map_or(0..0, |row| row..row + 1);
            if single_pass {
                if let Some((last_idx, range)) = page.last_mut()
                    && *last_idx == index
                {
                    *range = range.start.min(span.start)..range.end.max(span.end);
                } else {
                    page.push((index, span));
                }
            } else {
                match slot.get_mut(&index) {
                    Some(position) => {
                        let range = &mut page[*position].1;
                        *range = range.start.min(span.start)..range.end.max(span.end);
                    }
                    None => {
                        slot.insert(index, page.len());
                        page.push((index, span));
                    }
                }
            }
        }
    }
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}
