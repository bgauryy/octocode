//! How many rows a page lists: as many, from its row offset, as the response
//! publishes within the row's window. Each page is fitted on its own (the next
//! one starts at its row offset), so it is measured as published, its own
//! skeleton (pagination, summary, warnings, continuation, checkout) included,
//! and no reserve is guessed: no page but the last is short by more than the
//! row after it, and a listing that fits its window is one page. The rows a
//! page reads (their details, folder counts and text) are priced the same way
//! before it is built ([`Pricing`]): its rows and the one after it.
use super::rows::Row;
use octocode_contract_types::StructureSearchView;
use octocode_runtime_base::response::result::ToolError;
use std::collections::HashMap;

/// UTF-16 units `text` takes as a JSON string, and the comma after it.
fn item(text: &str) -> usize {
    octocode_engine::json_size::utf16_units(&serde_json::json!(text)).unwrap_or(0) + 1
}

/// What one directory's entries on a page cost so far.
struct Dir {
    count: usize,
    /// The first entry as a group member, and as its lone string.
    first: (usize, usize),
}

/// Response chars the entries of a page add as the response names them, row
/// paths ([`super::publish::named_rows`]), entry by entry: a root entry or a
/// directory's lone entry is one string (`dir/entry`, `dir` its row path), a
/// directory with several entries one folder group `{"<dir>/": […]}`,
/// opened once per page; a flat listing lists every entry as a string. Exact up to a
/// constant, which the measured skeleton carries.
#[derive(Default)]
struct Priced {
    flat: bool,
    /// The listed path as rows name it: what each entry's directory is below.
    prefix: String,
    total: usize,
    dirs: HashMap<String, Dir>,
}

impl Priced {
    fn add(&mut self, dir: &str, entry: &str) {
        let dir = super::group_dir(&self.prefix, dir);
        let root = matches!(dir.as_str(), "" | ".");
        let lone = || {
            if root {
                item(entry)
            } else {
                item(&format!("{dir}/{entry}"))
            }
        };
        if self.flat || root {
            self.total += lone();
            return;
        }
        let member = item(entry);
        match self.dirs.get_mut(&dir) {
            None => {
                let lone = lone();
                self.total += lone;
                self.dirs.insert(
                    dir,
                    Dir {
                        count: 1,
                        first: (member, lone),
                    },
                );
            }
            Some(group) => {
                if group.count == 1 {
                    // The lone string becomes a group of two: its header
                    // (whose comma the members' carry) and both members.
                    self.total = self.total - group.first.1
                        + octocode_runtime_base::response::groups::folder_header_chars(&dir)
                        - 1
                        + group.first.0;
                }
                group.count += 1;
                self.total += member;
            }
        }
    }
}

/// The entries' cost of each page length: `costs[n]` for the first `n`,
/// one less than the `files` array the response names them in. `prefix` is
/// the listed path as rows name it.
pub(super) fn costs(entries: &[(String, String)], prefix: &str, flat: bool) -> Vec<usize> {
    let mut priced = Priced {
        flat,
        prefix: prefix.to_owned(),
        ..Priced::default()
    };
    let mut costs = Vec::with_capacity(entries.len() + 1);
    costs.push(0);
    for (dir, entry) in entries {
        priced.add(dir, entry);
        costs.push(priced.total);
    }
    costs
}

/// What a page of `count` rows from its start adds to the entries it lists,
/// stating their shared time once (`true`) or not: `pages` of
/// [`Pricing::more`] measures it.
pub(super) type Skeleton<'s> = dyn FnMut(usize, bool) -> Result<usize, ToolError> + 's;

/// The least a row adds to a page that lists it: its name, one JSON string.
fn floor(row: &Row) -> usize {
    row.display_name().encode_utf16().count() + 3
}

/// The rows from a page's start that it may list, priced one at a time as
/// the page would publish them: their entries ([`Priced`]) beside what the
/// page adds to them ([`Skeleton`]). A page states once the time all its
/// rows share ([`super::rows::shared_prefix`]): while every row so far shares
/// one, each is priced without it; a row stating another time ends the
/// sharing for every page that lists it, and every row so far is priced with
/// its own time. Pricing ends at the first row past the window: the page
/// lists the rows before it, and holding that one lets the fit see that it
/// does not fit. The page lists these texts, so each row's is built once.
pub(super) struct Pricing {
    view: StructureSearchView,
    shared: super::rows::SharedTime,
    /// The entries priced, each without the time a page of them states once.
    least: Priced,
    /// The entries priced, each with its own time.
    whole: Priced,
    priced: usize,
    past: bool,
    /// The least the rows not yet priced add to a page listing them all.
    unpriced: Option<usize>,
}

impl Pricing {
    /// Pricing rows named below `prefix`, as [`costs`] names them.
    pub(super) fn new(view: StructureSearchView, prefix: &str, flat: bool) -> Self {
        let priced = || Priced {
            flat,
            prefix: prefix.to_owned(),
            ..Priced::default()
        };
        Self {
            view,
            shared: super::rows::SharedTime::new(view),
            least: priced(),
            whole: priced(),
            priced: 0,
            past: false,
            unpriced: None,
        }
    }

    /// The rows priced so far, from the page's start.
    pub(super) fn priced(&self) -> usize {
        self.priced
    }

    /// The last row priced is the first past the window.
    pub(super) fn past(&self) -> bool {
        self.past
    }

    fn add(&mut self, row: &Row, text: &str) {
        self.whole.add(&row.dir, text);
        // Only a details page states a time once.
        if self.view == StructureSearchView::Details {
            if row.states_time(self.view) {
                self.least
                    .add(&row.dir, &super::rows::without_time(text, &row.time()));
            } else {
                self.least.add(&row.dir, text);
            }
        }
        self.shared.add(row);
        self.priced += 1;
        if let Some(unpriced) = &mut self.unpriced {
            *unpriced = unpriced.saturating_sub(floor(row));
        }
    }

    /// Whether no page of `rows` listing every row priced fits `window`. A
    /// page listing all of them (`last`: no row of the window follows them)
    /// names no next page: it may fit where one that continues does not,
    /// until the rows not yet priced cannot fit beside those priced.
    fn over(
        &mut self,
        rows: &[Row],
        window: usize,
        last: bool,
        pages: &mut Skeleton<'_>,
    ) -> Result<bool, ToolError> {
        let shared = self.shared.shares();
        let entries = if shared {
            self.least.total
        } else {
            self.whole.total
        };
        // The pages that continue list at most every row but the window's
        // last; what a page adds grows with its counts' digits, so the
        // longest of them bounds what any shorter one adds: a row well
        // inside the window needs no measure of its own.
        let longest = rows.len() - usize::from(last);
        if self.priced < longest && pages(longest, shared)?.saturating_add(entries) <= window {
            return Ok(false);
        }
        if pages(self.priced, shared)?.saturating_add(entries) <= window {
            return Ok(false);
        }
        if !last || self.priced == rows.len() {
            return Ok(true);
        }
        let unpriced = *self
            .unpriced
            .get_or_insert_with(|| rows[self.priced..].iter().map(floor).sum());
        // That page states the shared time only beside entries without it.
        Ok(pages(rows.len(), false)?
            .saturating_add(entries)
            .saturating_add(unpriced)
            > window)
    }

    /// The texts of `rows` past those priced, through the first past
    /// `window` ([`Self::over`]): none when the last row priced is still
    /// past it.
    pub(super) fn more(
        &mut self,
        rows: &[Row],
        window: usize,
        last: bool,
        pages: &mut Skeleton<'_>,
    ) -> Result<Vec<String>, ToolError> {
        let mut texts = Vec::new();
        if self.past {
            if self.over(rows, window, last, pages)? {
                return Ok(texts);
            }
            self.past = false;
        }
        while let Some(row) = rows.get(self.priced) {
            let text = row.shown_as(self.view);
            self.add(row, &text);
            texts.push(text);
            if self.over(rows, window, last, pages)? {
                self.past = true;
                break;
            }
        }
        Ok(texts)
    }
}

/// How many of `entries` (the rows from the page's start, as its view shows
/// them) the page lists: the most whose page, as `measure` publishes it, fits
/// `window`; at least one, so a walk always moves (a wider row is split by the
/// response pager). The entries' own cost is priced exactly ([`Priced`]) and
/// the rest of the page measured, so a few measures settle it. When
/// `entries` are every row left (`rest`), the page that lists them all names
/// no next page: it is tried first, so a listing its window holds is one page
/// even where a shorter page, which continues, would not fit.
pub(super) fn rows_within(
    entries: &[(String, String)],
    (prefix, flat, rest): (&str, bool, bool),
    window: usize,
    mut measure: impl FnMut(usize) -> Result<usize, ToolError>,
) -> Result<usize, ToolError> {
    if entries.is_empty() {
        return Ok(0);
    }
    if rest && measure(entries.len())? <= window {
        return Ok(entries.len());
    }
    let costs = costs(entries, prefix, flat);
    // The most rows whose entries fit beside a skeleton of `skeleton` chars.
    let most = |skeleton: usize, below: usize| {
        (1..=below)
            .rev()
            .find(|&count| skeleton.saturating_add(costs[count]) <= window)
            .unwrap_or(1)
    };
    let mut count = 1;
    let mut published = measure(count)?;
    let guess = most(published.saturating_sub(costs[1]), entries.len());
    if guess != count {
        count = guess;
        published = measure(count)?;
    }
    while published > window && count > 1 {
        count = most(published.saturating_sub(costs[count]), count - 1);
        published = measure(count)?;
    }
    while count < entries.len() {
        let wider = measure(count + 1)?;
        if wider > window {
            break;
        }
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests;
