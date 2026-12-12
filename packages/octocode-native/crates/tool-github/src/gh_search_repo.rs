//! ghSearchRepo: repository search, or an owner-only repository listing.
mod access;
mod counts;
mod keywords;
mod language;
mod leads;
pub(crate) mod lines;
pub mod owner_listing;
mod page;
#[cfg(test)]
mod provider_tests;
mod query;
mod rows;
#[cfg(test)]
mod tests;
mod walk;

use crate::gh_shared::{
    GhFailure, Rerun, lean_rows, pick_rows, rerun_renamed, search_failure, search_may_be_renamed,
    with_search_repair,
};
use octocode_contract_types::{GhSearchRepoQuery, KeptRepositories};
use octocode_github::{
    GitHubProvider, ProviderError, ProviderErrorKind, ProviderErrorReason, RepositorySearchItem,
    RequestContext,
};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{ToolData, add_hints};
use serde_json::{Value, json};

use language::ignored_language;
use leads::{include_archived, repository_output};
use owner_listing::owner_listing;
use page::RepoPage;
use rows::{repository_row, wanted_topics};
use walk::{Candidate, SearchRead, Window};

/// Exact repository page `query` reads ([`access::exact`]), so a batch sharing
/// `(owner, repo)` asks `GET /repos/{owner}/{repo}` once.
pub fn warm_repository(query: &serde_json::Value) -> Option<(String, String)> {
    let query = serde_json::from_value::<GhSearchRepoQuery>(query.clone()).ok()?;
    access::exact(&query).map(|(owner, repo)| (owner.to_owned(), repo.to_owned()))
}

/// Run one ghSearchRepo row; a page fills `window`, the row's share of the
/// response page.
pub async fn run(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    request: Result<&RequestContext, ProviderError>,
    window: Option<usize>,
) -> Result<ToolData, GhFailure> {
    let context = request.as_ref().ok().copied();
    let result = match request {
        Ok(context) => execute(provider, query, context, window).await,
        Err(error) => Err(error),
    };
    let error = match result {
        Ok(output) => return Ok(output),
        Err(error) => error,
    };
    // An owner listing's bare 404 is the login itself.
    let missing_owner = owner_only(query)
        .filter(|_| error.kind == ProviderErrorKind::NotFound && error.reason.is_none());
    if let (Some(context), Some(owner), None) = (context, access::owner(query), access::repo(query))
        && crate::gh_shared::repository_not_found(&error)
    {
        return unsearchable_owner(provider, error, owner, context).await;
    }
    let window = octocode_runtime_base::response::page_windows::row_window(window);
    let mut failure = with_search_repair(
        search_failure(error),
        ToolId::GhSearchRepo,
        query,
        read_size(query, &Shape::of(query), window),
        access::owner(query),
        access::repo(query),
    );
    if let Err(refusal) = keywords::parse(&access::keywords(query))
        && let Some(repair) = leads::one_search_per_combination(query, refusal.searches)
    {
        failure.calls = Some(Box::new(json!({ "repair": repair })));
    }
    // The message names the login; no repair lead exists for it.
    if let Some(owner) = missing_owner {
        return Err(GhFailure {
            message: crate::gh_shared::owner_not_found_message(owner),
            ..failure
        }
        .hint(crate::gh_shared::OWNER_SPELLING_HINT));
    }
    // A repository that did not resolve names its owner when no such login
    // exists, as every read does.
    Err(match (context, access::owner(query)) {
        (Some(context), Some(owner)) => {
            crate::gh_shared::failed_read::name_missing_owner(provider, failure, owner, context)
                .await
        }
        _ => failure,
    })
}

/// An owner-wide search GitHub refuses (`422`, nothing it can search): an
/// owner with no repository this token sees, which an empty page says as its
/// listing does, or a login nobody has.
async fn unsearchable_owner(
    provider: &GitHubProvider,
    error: ProviderError,
    owner: &str,
    context: &RequestContext,
) -> Result<ToolData, GhFailure> {
    match provider.transport.confirm_user(owner, context).await {
        Ok(()) => {
            let mut empty = ToolData::from(json!({ "repositories": [] }));
            empty.status = Some("empty");
            add_hints(&mut empty.data, [no_visible_repository(owner)]);
            Ok(empty)
        }
        Err(missing) if missing.reason == Some(ProviderErrorReason::UserNotFound) => {
            let message = crate::gh_shared::owner_not_found_message(owner);
            Err(GhFailure::new(error, message).hint(crate::gh_shared::OWNER_SPELLING_HINT))
        }
        Err(_) => Err(search_failure(error)),
    }
}

/// Rows the first provider page of each page of a walk holds: the caller's
/// `limit`, else the rows the page's window holds at a typical row's price
/// ([`Shape::typical_price`]), within GitHub's largest page
/// ([`octocode_github::MAX_PER_PAGE`]). A request size, never a bound on
/// what a page shows: a page reads on across provider pages until its
/// window holds ([`walk::search_rows`]). One size for every page of a walk,
/// so a provider page one page read is the request the next page reuses
/// (the walk's journal). GitHub answers a smaller search page sooner (live,
/// 2026-12-04: 100 rows about 4.2 s cold, 80 about 3.3 s, 60 about 2.5 s), so
/// a first page asks for what it can show, in one request when its rows are
/// typical; a small `limit` keeps a small read (about 0.8 s for 10). A
/// listing's time hardly grows with its page (live, 2026-12-12: 73 rows
/// 0.76 s, 100 rows 0.90 s) while each further page is a request of its own,
/// so a listing without `limit`, and one that keeps only archived rows (the
/// last of an owner's pushes), reads GitHub's largest.
fn read_size(query: &GhSearchRepoQuery, shape: &Shape, window: usize) -> usize {
    let listing = owner_only(query).is_some();
    match access::limit(query) {
        Some(limit) if !listing || access::archive(query) != KeptRepositories::Only => limit,
        None if !listing => window / shape.typical_price().max(1),
        _ => octocode_github::MAX_PER_PAGE,
    }
    .clamp(1, octocode_github::MAX_PER_PAGE)
}

pub(crate) async fn execute(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    context: &RequestContext,
    window: Option<usize>,
) -> Result<ToolData, ProviderError> {
    if let Some((owner, repo)) = access::exact(query) {
        return exact_repository(provider, query, owner, repo, context).await;
    }
    leads::reject_qualifier_keywords(&access::keywords(query))?;
    if let Err(refusal) = keywords::parse(&access::keywords(query)) {
        return Err(ProviderError::new(
            ProviderErrorKind::Validation,
            refusal.message,
        ));
    }
    let offset = access::row_offset(query);
    // `limit` sizes every page, a cursor page as the first.
    let limit = access::limit(query);
    let window = octocode_runtime_base::response::page_windows::row_window(window);
    let shape = Shape::of(query);
    let price = |item: &RepositorySearchItem| shape.price(item);
    let mut enough = Window::new(window, limit, &price);
    let read = read_rows(
        provider,
        query,
        (offset, read_size(query, &shape, window)),
        context,
        &mut enough,
    )
    .await;
    // GitHub search does not follow renames: a search inside one
    // repository that a rename could explain reruns once under the
    // canonical name.
    if let (Some(owner), Some(repo)) = (access::owner(query), access::repo(query))
        && search_may_be_renamed(
            &read,
            |read| matches!(read, Read::Search(found) if found.rows.is_empty() && found.matched == 0),
        )
    {
        let rerun = |renamed: GhSearchRepoQuery| async move {
            Box::pin(execute(provider, &renamed, context, Some(window))).await
        };
        if let Rerun::Renamed(output) =
            rerun_renamed(provider, query, owner, repo, context, rerun).await?
        {
            return Ok(output);
        }
    }
    let walked = Walked::of(read?, offset, &shape)?;
    let empty = walked.rows.is_empty() && !walked.past_end() && !walked.capped();
    let (ignored_language, widening) = match walked.search {
        // Only a complete answer is worth asking wider.
        Some(_) if empty && !walked.incomplete => (
            None,
            widening(provider, leads::wider_searches(query), context).await?,
        ),
        Some(_) => (
            ignored_language(provider, query, &walked.rows, context).await,
            None,
        ),
        // A listing reads wider only past rows its filter left out.
        None if empty && !walked.filtered.is_empty() => {
            (None, leads::widening(leads::wider_searches(query), &[]))
        }
        None => (None, None),
    };
    // The rest past GitHub's window: the first page states the cap and
    // carries the way past it.
    let split = (offset == 0 && walked.capped())
        .then(|| {
            let now = octocode_runtime_base::civil_date::unix_secs();
            leads::split_by_creation(query, leads::split_moment(now))
        })
        .flatten();
    let page = Page {
        query,
        walked: &walked,
        ignored_language,
        split,
        widening,
        shape: &shape,
    };
    let count = page.fit(window, limit);
    Ok(page.build(count))
}

/// The wider `searches` of an empty one, counted by one GraphQL request so
/// the page offers only those that match something.
async fn widening(
    provider: &GitHubProvider,
    searches: Vec<leads::Wider>,
    context: &RequestContext,
) -> Result<Option<leads::Widening>, ProviderError> {
    let terms = searches.iter().map(|search| search.terms.clone()).collect();
    let counts = counts::search_counts(provider, terms, context).await?;
    Ok(leads::widening(searches, &counts))
}

/// An owner GitHub knows with nothing this token can list.
fn no_visible_repository(owner: &str) -> String {
    format!("`{owner}` exists but lists no repositories visible to this token; no filter hid any.")
}

/// What one page read: a search's rows and facts, or an owner listing's.
enum Read {
    Search(SearchRead),
    Listing {
        listing: owner_listing::OwnerListing,
        /// The repositories the listing walks, counted on its first page.
        total: Option<usize>,
    },
}

/// The rows a page may show from `offset`, `per` rows a provider page,
/// read until `enough` holds: an owner's REST listing (no 1,000-result
/// search window; its first page counts the repositories it walks beside
/// them) or a search.
async fn read_rows(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    (offset, per): (usize, usize),
    context: &RequestContext,
    enough: &mut (dyn walk::Enough + Send),
) -> Result<Read, ProviderError> {
    if let Some(owner) = owner_only(query) {
        let archive = access::archive(query);
        let listing = owner_listing(
            provider,
            (owner, access::order(query)),
            archive,
            (offset, per),
            context,
            enough,
        );
        if offset > 0 {
            return Ok(Read::Listing {
                listing: listing.await?,
                total: None,
            });
        }
        let (listing, total) = tokio::join!(
            listing,
            counts::owner_repositories(provider, owner, archive, context)
        );
        return Ok(Read::Listing {
            listing: listing?,
            total: total?,
        });
    }
    walk::search_rows(
        provider,
        (query::repositories(query), access::search_sort(query)),
        (offset, per),
        context,
        enough,
    )
    .await
    .map(Read::Search)
}

/// How a page's rows are shaped: the row a repository publishes as, and
/// its price as one more listed row ([`walk::row_chars`]).
struct Shape {
    wanted: Vec<String>,
    fields: Vec<String>,
    detail: Vec<&'static str>,
}

impl Shape {
    fn of(query: &GhSearchRepoQuery) -> Self {
        // A page ordered by a row field (an owner listing by push time, a
        // search by forks or update time) states that field on each row.
        let sorted = access::sorted_detail(query);
        let mut detail = LISTED_DETAIL
            .iter()
            .copied()
            .filter(|field| Some(*field) != sorted)
            .collect::<Vec<_>>();
        // Under `archive:"only"` every row is archived: the request says it.
        if access::archive(query) == KeptRepositories::Only {
            detail.push("archived");
        }
        Self {
            wanted: wanted_topics(query),
            fields: access::fields(query),
            detail,
        }
    }

    fn row(&self, item: RepositorySearchItem) -> Result<Value, ProviderError> {
        repository_row(item, &self.wanted, &self.fields)
    }

    /// `rows` as a page lists them: lean, or the `fields` pick, each value
    /// every row shares stated once ([`hoist_marks`]), the owner they share
    /// once, then one line each ([`lines`]).
    fn publish(&self, value: &mut Value) {
        lean_rows(value, "repositories", &self.detail, &self.fields);
        pick_rows(value, "repositories", REPO_ID, &self.fields);
        hoist_marks(value);
        lines::as_lines(value);
    }

    /// One row as a page of rows of several owners lists it: its line
    /// names its owner, so a price never counts on a shared one.
    fn priced_row(&self, row: Value) -> Value {
        let mut page = json!({ "repositories": [row] });
        lean_rows(&mut page, "repositories", &self.detail, &self.fields);
        pick_rows(&mut page, "repositories", REPO_ID, &self.fields);
        lines::repository_line(page["repositories"][0].take(), None)
    }

    /// Response chars a typical row of this shape takes, its `owner` with
    /// it (a search's rows rarely share one): the row of a repository whose
    /// names and description run at the low end of live default searches
    /// (2026-12-04: two searches' rows took 97 chars at the 10th percentile,
    /// 124 at the median), so a page of typical rows fits the read it
    /// sizes ([`read_size`]). A `fields` pick prices its own row.
    fn typical_price(&self) -> usize {
        let typical = json!({
            "full_name": "octo-owner/octo-project", "name": "octo-project",
            "html_url": "https://github.com/octo-owner/octo-project",
            "default_branch": "main",
            "description": "Parses, formats and checks typical input",
            "stargazers_count": 1_234, "forks_count": 123,
            "pushed_at": "2026-01-01T00:00:00Z", "language": "Rust",
        });
        let Some(row) = serde_json::from_value::<RepositorySearchItem>(typical)
            .ok()
            .and_then(|item| self.row(item).ok())
        else {
            return 1;
        };
        octocode_engine::json_size::utf16_units(&self.priced_row(row)).unwrap_or(0) + 1
    }

    fn price(&self, item: &RepositorySearchItem) -> usize {
        let Ok(row) = self.row(item.clone()) else {
            return 0;
        };
        walk::row_chars(self.priced_row(row))
    }
}

/// The values a row carries that every listed row of a page (two or more)
/// may state alike: its marks when set or picked (a pick's `archived: false`
/// on every row), its default branch and its language. One every row states
/// alike is stated once, on the page, and those rows omit it.
const MARKS: [&str; 5] = [
    "archived",
    "fork",
    "visibility",
    "defaultBranch",
    "language",
];

/// Each of [`MARKS`] every one of the page's rows (two or more) states
/// alike, moved onto the page.
fn hoist_marks(value: &mut Value) {
    let Some(rows) = value["repositories"].as_array_mut() else {
        return;
    };
    let shared = MARKS
        .iter()
        .filter_map(|mark| {
            let first = rows.first()?.get(*mark)?.clone();
            (rows.len() > 1 && rows.iter().all(|row| row.get(*mark) == Some(&first)))
                .then_some((*mark, first))
        })
        .collect::<Vec<_>>();
    for (mark, _) in &shared {
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            row.shift_remove(*mark);
        }
    }
    for (mark, mark_value) in shared {
        value[mark] = mark_value;
    }
}

/// A search's own facts: GitHub's match count, the reachable window, and
/// where its results ended when a provider page came back short.
#[derive(Clone, Copy)]
struct SearchFacts {
    matched: usize,
    reachable: usize,
    ended_at: Option<usize>,
}

/// The rows one page read from its offset, whole, at their places in the
/// provider's order, with what the read learned about the rest.
struct Walked {
    offset: usize,
    rows: Vec<Value>,
    places: Vec<usize>,
    /// An owner listing's rows its archive filter left out, by place.
    filtered: Vec<usize>,
    search: Option<SearchFacts>,
    /// An owner listing's last provider page linked a next one.
    listing_more: bool,
    total: Option<usize>,
    incomplete: bool,
    sso_partial: Vec<u64>,
}

impl Walked {
    fn of(read: Read, offset: usize, shape: &Shape) -> Result<Self, ProviderError> {
        let (candidates, mut walked) = match read {
            Read::Search(found) => (
                found.rows,
                Self {
                    offset,
                    rows: Vec::new(),
                    places: Vec::new(),
                    filtered: Vec::new(),
                    search: Some(SearchFacts {
                        matched: found.matched,
                        reachable: found.reachable,
                        ended_at: found.ended_at,
                    }),
                    listing_more: false,
                    total: Some(found.reachable),
                    incomplete: found.incomplete,
                    sso_partial: found.sso_partial,
                },
            ),
            Read::Listing { listing, total } => (
                listing.kept,
                Self {
                    offset,
                    rows: Vec::new(),
                    places: Vec::new(),
                    filtered: listing.filtered,
                    search: None,
                    listing_more: listing.more,
                    total,
                    incomplete: false,
                    sso_partial: Vec::new(),
                },
            ),
        };
        for Candidate { place, item } in candidates {
            walked.rows.push(shape.row(item)?);
            walked.places.push(place);
        }
        Ok(walked)
    }

    /// Where the page after the first `count` rows starts, when one follows.
    fn next_after(&self, count: usize) -> Option<usize> {
        let next = self.places.get(count.checked_sub(1)?)? + 1;
        let more = match self.search {
            Some(search) => next < search.ended_at.unwrap_or(usize::MAX).min(search.reachable),
            None => count < self.places.len() || self.listing_more,
        };
        more.then_some(next)
    }

    /// The listing's rows the archive filter left out before `next` (or of
    /// everything read when no page follows).
    fn filtered_before(&self, next: Option<usize>) -> usize {
        next.map_or(self.filtered.len(), |next| {
            self.filtered.iter().filter(|place| **place < next).count()
        })
    }

    /// A later page that read nothing: the walk's rows ended before it.
    fn past_end(&self) -> bool {
        self.offset > 0
            && self.rows.is_empty()
            && match self.search {
                Some(search) => search.reachable > 0,
                None => self.filtered.is_empty(),
            }
    }

    fn capped(&self) -> bool {
        self.search
            .is_some_and(|search| search.matched > search.reachable)
    }
}

/// One page of a walk, built for any count of its rows: the page is fitted
/// to its window by building it.
struct Page<'a> {
    query: &'a GhSearchRepoQuery,
    walked: &'a Walked,
    ignored_language: Option<String>,
    split: Option<Value>,
    widening: Option<leads::Widening>,
    shape: &'a Shape,
}

impl Page<'_> {
    /// How many rows the page shows: the most whose page, as the response
    /// publishes and serves it (`read_share::published_row_chars`, its walk's
    /// block as `pager::continuing_block_chars`), fits `window`; at
    /// most the page's `limit`; at least one, so a walk always moves (a
    /// wider row is split by the response pager).
    fn fit(&self, window: usize, limit: Option<usize>) -> usize {
        let candidates = self.walked.rows.len().min(limit.unwrap_or(usize::MAX));
        if candidates == 0 {
            return 0;
        }
        // A page that reads on is served with its walk as the reply's `next`
        // beside the saved page's expiry (and, read back, `replayed`): it
        // reserves that block at its widest, so the pager never cuts it.
        let measure = |count: usize| {
            let mut data = self.build(count).data;
            let continues = data
                .get_mut("next")
                .and_then(Value::as_object_mut)
                .and_then(|next| next.shift_remove("nextPage"))
                .is_some();
            if data["next"]
                .as_object()
                .is_some_and(serde_json::Map::is_empty)
                && let Some(data) = data.as_object_mut()
            {
                data.shift_remove("next");
            }
            octocode_runtime_base::response::read_share::published_row_chars(
                ToolId::GhSearchRepo,
                &data,
            ) + if continues {
                octocode_runtime_base::response::pager::continuing_block_chars(ToolId::GhSearchRepo)
            } else {
                0
            }
        };
        if measure(candidates) <= window {
            return candidates;
        }
        let most = candidates - 1;
        if most <= 1 || measure(1) > window {
            return 1;
        }
        let (mut low, mut high) = (1, most);
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if measure(middle) <= window {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    }

    /// The row listing the first `count` rows read.
    fn build(&self, count: usize) -> ToolData {
        let (query, walked) = (self.query, self.walked);
        let next = walked.next_after(count);
        let past_end = walked.past_end();
        let page = RepoPage {
            offset: walked.offset,
            next,
            matched: walked.search.map_or(0, |search| search.matched),
            total: walked.total,
            incomplete: walked.incomplete,
            sso_partial: walked.sso_partial.clone(),
            archive_filtered: walked.filtered_before(next),
            past_end,
        };
        let mut value = page.value(walked.rows[..count].to_vec());
        if let Some(next) = next
            && let Some(call) = octocode_runtime_base::response::collection::continued_page(
                ToolId::GhSearchRepo,
                octocode_runtime_base::response::result::query_row(query, &["rowOffset"]),
                "rowOffset",
                next,
                &[],
            )
        {
            octocode_runtime_base::response::collection::insert_row_walk(
                &mut value,
                ToolId::GhSearchRepo,
                call,
            );
        }
        // With archive exclusion, a listing page left empty by the archived
        // repositories it left out offers the same listing including them:
        // the recovery of an empty row (a row with repositories is the
        // answer).
        if access::archive(query) == KeptRepositories::Exclude
            && page.archive_filtered > 0
            && count == 0
        {
            value["calls"]["includeArchived"] = include_archived(query);
        }
        page.disclose(&mut value, query, self.ignored_language.clone());
        // A search states the creation window it read: what tells the parts
        // of a split (`next.split`), each run from a cursor, apart.
        if let GhSearchRepoQuery::Search(_) = query
            && let Some(created) =
                access::filters(query).and_then(|filters| filters.created_at.as_ref())
            && let Ok(window) = serde_json::to_value(created)
        {
            value["createdAt"] = window;
        }
        self.shape.publish(&mut value);
        let empty = count == 0;
        let mut output = repository_output(
            value,
            self.widening.as_ref(),
            empty && next.is_none() && !past_end,
            (walked.capped(), self.split.clone()),
        );
        // The owner exists (the listing answered) and lists nothing, with no
        // archive filter to blame: say so instead of leaving a bare empty.
        let owner_has_no_repositories = empty
            && walked.offset == 0
            && walked.search.is_none()
            && !walked.listing_more
            && walked.filtered.is_empty();
        if owner_has_no_repositories && let Some(owner) = access::owner(query) {
            add_hints(&mut output.data, [no_visible_repository(owner)]);
        }
        output
    }
}

/// `owner`+`repo` alone ([`access::exact`]): that repository's row, with its
/// default branch, from the repository endpoint; no search request and no page.
async fn exact_repository(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    owner: &str,
    repo: &str,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let item = provider.transport.repository(owner, repo, context).await?;
    // GitHub answers a renamed repository's old name with the new one.
    let renamed = item
        .full_name
        .split_once('/')
        .filter(|(to_owner, to_repo)| {
            !to_owner.eq_ignore_ascii_case(owner) || !to_repo.eq_ignore_ascii_case(repo)
        })
        .map(|(to_owner, to_repo)| (to_owner.to_owned(), to_repo.to_owned()));
    let fields = access::fields(query);
    let row = repository_row(item, &[], &fields)?;
    let mut value = json!({ "repositories": [row] });
    lean_rows(&mut value, "repositories", EXACT_DETAIL, &fields);
    pick_rows(&mut value, "repositories", REPO_ID, &fields);
    lines::as_lines(&mut value);
    // The row is the answer: no lead (the tool description routes to
    // ghStructure), and a renamed repository's warning names it as it is now.
    if let Some(to) = renamed {
        value["warnings"] = json!([crate::gh_shared::renamed_warning(owner, repo, &to)]);
    }
    Ok(ToolData::from(value))
}

/// A repository row's id and its `visibility` mark: a `fields` pick keeps
/// them, so a private row stays marked.
const REPO_ID: &[&str] = &["owner", "repo", "visibility"];

/// What a listed row leaves to a `fields` pick: a search or an owner listing
/// answers with each repository's name, stars and description (and its
/// `archived`, `fork` and `visibility` marks), which choose the repository;
/// its branch, language, license, dates, forks, homepage, open issue count
/// and size are read by `fields` or by `operation: get`.
const LISTED_DETAIL: &[&str] = &[
    "defaultBranch",
    "language",
    "license",
    "pushedAt",
    "createdAt",
    "topics",
    "forks",
    "updatedAt",
    "homepage",
    "openIssuesCount",
    "sizeKiB",
];

/// What one repository's own row leaves to a `fields` pick: `get` names the
/// repository, its default branch, its size in stars, its language and
/// license, and when it was last pushed.
const EXACT_DETAIL: &[&str] = &[
    "createdAt",
    "topics",
    "forks",
    "updatedAt",
    "homepage",
    "openIssuesCount",
    "sizeKiB",
];

/// The filters a query can set beside its keywords, by wire name, one
/// group each: the one table every narrowing check reads.
const FILTERS: &[&[&str]] = &[&["filters"], &["matchIn"]];

fn owner_only(query: &GhSearchRepoQuery) -> Option<&str> {
    match query {
        GhSearchRepoQuery::List(q) => Some(&q.owner),
        _ => None,
    }
}

/// This tool's output facts for the shared response stages.
pub struct Output;
impl octocode_runtime_base::response::output::ToolOutput for Output {}
