//! How many rows a page lists: as many, from its row offset, as the response
//! publishes within the row's window. Each page is fitted on its own (the next
//! one starts at its row offset), so it is measured as published, its own
//! skeleton (pagination, summary, warnings, continuation, checkout) included,
//! and no reserve is guessed: no page but the last is short by more than the
//! row after it, and a listing that fits its window is one page.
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

/// Rows from the page's start that may fit `window`: through the first one
/// past it when each is priced at the least its entry can cost (its text
/// before the details a page reads, one string, without the time a page
/// states once when its rows share it, `rows::shared_time`). The page lists
/// fewer; one more than it can hold lets the fit see that the next does not
/// fit.
pub(super) fn candidates(rows: &[Row], view: StructureSearchView, window: usize) -> usize {
    let mut used = 0usize;
    for (at, row) in rows.iter().enumerate() {
        let least = super::rows::without_time(row.shown_as(view), &row.time());
        used = used.saturating_add(item(&least));
        if used > window {
            return at + 1;
        }
    }
    rows.len()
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
