//! The repositories one page may show, read from its row offset in GitHub's
//! order: provider pages of one size for the whole walk, read until they hold
//! more rows than the page can show, the page's `limit`, or the end.
use crate::gh_shared::SearchWindow;
use octocode_github::{
    GitHubProvider, ProviderError, RepositorySearchItem, RepositorySearchRequest, RequestContext,
};
use serde_json::Value;

/// One repository a page may show, at its place in the provider's order.
pub struct Candidate {
    pub(super) place: usize,
    pub(super) item: RepositorySearchItem,
}

/// Whether the rows read so far are enough for the page: more than it can
/// show, or the page's `limit`. Reading stops there.
pub trait Enough {
    fn holds(&mut self, rows: &[Candidate]) -> bool;
}

/// The rows of a page's window, priced at the least each can publish: its
/// shaped row without `owner`, which a page whose rows share it states once
/// (`/data/owner`), and with it once two of them name different owners,
/// since no page showing both states it once. Rows past the window are
/// surely past what the page shows; a page also stops at `limit` rows.
pub(super) struct Window<'a> {
    chars: usize,
    limit: Option<usize>,
    price: &'a (dyn Fn(&RepositorySearchItem) -> usize + Sync),
    priced: usize,
    used: usize,
    /// What the priced rows' `owner` members take, and whether the rows
    /// share one owner.
    owners: usize,
    shared: Owners,
}

/// The owners of the rows a [`Window`] priced so far.
enum Owners {
    None,
    /// Every row names this one.
    One(String),
    /// Two rows name different owners: each row states its own.
    Several,
}

impl<'a> Window<'a> {
    pub(super) fn new(
        chars: usize,
        limit: Option<usize>,
        price: &'a (dyn Fn(&RepositorySearchItem) -> usize + Sync),
    ) -> Self {
        Self {
            chars,
            limit,
            price,
            priced: 0,
            used: 0,
            owners: 0,
            shared: Owners::None,
        }
    }
}

impl Enough for Window<'_> {
    fn holds(&mut self, rows: &[Candidate]) -> bool {
        // Pricing shapes a copy of every candidate. A full explicit limit
        // already decides the walk, whatever those rows cost to publish.
        if self.limit.is_some_and(|limit| rows.len() >= limit) {
            return true;
        }
        for row in &rows[self.priced.min(rows.len())..] {
            self.used = self.used.saturating_add((self.price)(&row.item));
            self.priced += 1;
            if self.used > self.chars {
                return true;
            }
            let owner = row.item.full_name.split('/').next().unwrap_or_default();
            // `"owner":"<login>",` beside the row's other members.
            self.owners = self.owners.saturating_add(
                octocode_engine::json_size::utf16_units(owner)
                    .unwrap_or(0)
                    .saturating_add(r#""owner":,"#.len()),
            );
            self.shared = match std::mem::replace(&mut self.shared, Owners::None) {
                Owners::None => Owners::One(owner.to_owned()),
                Owners::One(first) if first == owner => Owners::One(first),
                Owners::One(_) | Owners::Several => Owners::Several,
            };
        }
        let used = match self.shared {
            Owners::Several => self.used.saturating_add(self.owners),
            Owners::None | Owners::One(_) => self.used,
        };
        used > self.chars
    }
}

/// A search page's rows from its offset and GitHub's facts about the search.
pub(super) struct SearchRead {
    pub(super) rows: Vec<Candidate>,
    /// GitHub's own match count, from the first provider page read.
    pub(super) matched: usize,
    /// The matches GitHub's 1,000-result window serves at this walk's
    /// provider page size.
    pub(super) reachable: usize,
    /// Where the results end, when the last provider page of the window (or
    /// an empty one) came back short of the reachable end: GitHub's count can
    /// run ahead of its pages.
    pub(super) ended_at: Option<usize>,
    pub(super) incomplete: bool,
    /// Organizations GitHub withheld from the answer (SAML enforcement).
    pub(super) sso_partial: Vec<u64>,
}

/// The search's rows from provider row `offset`, `per` rows a provider page
/// (the same size on every page of the walk, so each provider page is one
/// request the walk's later pages reuse), until `enough` holds or the
/// reachable results end.
pub(super) async fn search_rows(
    provider: &GitHubProvider,
    (query, sort): (String, Option<String>),
    (offset, per): (usize, usize),
    context: &RequestContext,
    enough: &mut (dyn Enough + Send),
) -> Result<SearchRead, ProviderError> {
    let per = per.max(1);
    let mut read = SearchRead {
        rows: Vec::new(),
        matched: 0,
        reachable: 0,
        ended_at: None,
        incomplete: false,
        sso_partial: Vec::new(),
    };
    let mut page = offset / per + 1;
    let mut skip = offset % per;
    loop {
        let data = provider
            .transport
            .search_repositories(
                &RepositorySearchRequest {
                    query: query.clone(),
                    sort: sort.clone(),
                    page,
                    per_page: per,
                },
                context,
            )
            .await?;
        if page == offset / per + 1 {
            read.matched = data.total_count;
            read.reachable = SearchWindow::PageStart.reach(data.total_count, per).total;
        }
        let incomplete = data.incomplete_results;
        read.incomplete |= incomplete;
        for organization in data.sso_partial_organizations {
            if !read.sso_partial.contains(&organization) {
                read.sso_partial.push(organization);
            }
        }
        let first = (page - 1) * per;
        let got = data.items.len();
        for (at, item) in data.items.into_iter().enumerate().skip(skip) {
            let place = first + at;
            if place >= read.reachable {
                break;
            }
            read.rows.push(Candidate { place, item });
        }
        skip = 0;
        // GitHub can serve a page short of its size mid-search (measured live:
        // 99 of 100 repositories on page 2 of 286): the next page still
        // holds rows. Only an empty page, or the window's last page, ends the
        // results there, whatever GitHub's count; an incomplete page may only
        // have lost rows (its retry reads them).
        let last = got == 0 || first + per >= read.reachable;
        if last && !incomplete && first + got < read.reachable {
            read.ended_at = Some((first + got).max(offset));
        }
        if last || enough.holds(&read.rows) {
            return Ok(read);
        }
        page += 1;
    }
}

/// Response chars `row` adds to a page as one more listed row: its JSON and
/// the comma beside it, without what a page whose rows share it states once
/// (`owner`, the marks): the least it can cost ([`Window`]).
pub(super) fn row_chars(mut row: Value) -> usize {
    if let Some(row) = row.as_object_mut() {
        for shared in ["owner", "archived", "fork", "visibility"] {
            row.shift_remove(shared);
        }
    }
    octocode_engine::json_size::utf16_units(&row).unwrap_or(0) + 1
}
