//! GraphQL pull-request fast path.
//!
//! One GraphQL request can serve a first page of several PR collections at
//! once. This module decides eligibility, runs that request, reads on from a
//! connection's end cursor until the first page is covered, and projects the
//! GraphQL shape into the REST-shaped values the rest of the tool consumes,
//! with per-collection completeness state.

use super::window::{MAX_COLLECTION_BATCHES, MAX_FILE_BATCHES, MAX_PR_COMMIT_BATCHES};
use super::{HistoryItemRequest, ItemOperation};
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::sections::Section;
use octocode_github::{GraphQlError, ProviderError, RequestContext};
use serde_json::{Value, json};

mod document;
#[cfg(test)]
pub(super) use document::MAX_NODES_IDS;
mod errors;
mod projection;
#[cfg(test)]
mod tests;

use document::{
    COMMITS, CONNECTION_PAGE, Connection, DISCUSSION, FILES, REVIEWS, pull_request_document,
};
pub(in crate::gh_get_history_item) use errors::error_field;
pub(super) use projection::actor_login;
pub(super) use projection::{
    GraphqlCollection, map_graphql_comments, map_graphql_commits, map_graphql_files,
    map_graphql_reviews,
};
use projection::{files_have_complete_metadata, graphql_collection_state, map_graphql_pr_metadata};

/// The first-page PR served by GraphQL: REST-shaped metadata, the raw
/// GraphQL node, and per-collection completeness.
pub(super) struct GraphqlPr {
    pub(super) raw: Value,
    pub(super) source: Value,
    pub(super) files: GraphqlCollection,
    pub(super) discussion: GraphqlCollection,
    pub(super) reviews: GraphqlCollection,
    pub(super) commits: GraphqlCollection,
}

/// What GraphQL serves for one read: the wanted collections that no filter
/// narrows. A filtered collection needs every provider batch, which REST
/// reads at once from the PR's counts with full rows (a rename's previous
/// path, which an `include` scope matches); GraphQL would page it one
/// cursor at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct GraphqlWants {
    /// The requested header counts include filtered sections loaded by REST.
    sections: super::Sections,
    pub(super) files: bool,
    pub(super) discussion: bool,
    pub(super) reviews: bool,
    pub(super) commits: bool,
}

impl GraphqlWants {
    pub(super) fn of(query: &HistoryItemRequest) -> Self {
        let wants = query.sections();
        // A filtered discussion (`matchString`, `bots:false`) is scanned
        // from its first REST batch.
        let unmatched = super::text::needle(query).is_none();
        let everyone = gh_get_history_item_query::bots(query);
        Self {
            sections: wants,
            // GraphQL file nodes carry no patch, which hunk headers are read from.
            files: wants.lists_files()
                && !wants.has(Section::Hunks)
                && unmatched
                && !gh_get_history_item_query::has_file_filter(&query.query),
            discussion: wants.has(Section::Comments) && unmatched && everyone,
            reviews: wants.has(Section::Reviews) && unmatched && everyone,
            commits: wants.lists_commits(),
        }
    }

    fn count(self) -> usize {
        [self.files, self.discussion, self.reviews, self.commits]
            .into_iter()
            .filter(|wanted| *wanted)
            .count()
    }
}

/// One first-page connection can share its GraphQL request with the PR header,
/// replacing separate REST header and collection reads. Body-only reads stay
/// on REST, and patches require REST because GraphQL returns no patch text.
pub(super) fn graphql_complete_collection_eligible(query: &HistoryItemRequest) -> bool {
    if gh_get_history_item_query::operation(query) != ItemOperation::PullRequest {
        return false;
    }
    // A path-scoped review must check the raw inline count before filtering.
    // Only the REST header counts individual comments rather than threads.
    if gh_get_history_item_query::page(query).unwrap_or(1) > 1
        || gh_get_history_item_query::review_path(query).is_some()
        || query.sections().has(Section::Patches)
    {
        return false;
    }
    GraphqlWants::of(query).count() > 0
}

/// The GraphQL document and variables of `query`'s first-page read: what
/// [`graphql_pull_request`] sends, and what a batch's warm-up answers for it
/// ([`warm_pull_requests`]). `None` without a pull-request number.
fn first_page_read(query: &HistoryItemRequest, wants: GraphqlWants) -> Option<(String, Value)> {
    let number = gh_get_history_item_query::number(query)?;
    let (document, bound) = pull_request_document(&wants);
    let mut variables = json!({
        "owner": gh_get_history_item_query::owner(query),
        "repo": gh_get_history_item_query::repo(query),
        "number": number
    });
    for (variable, first) in bound {
        variables[variable] = json!(first);
    }
    Some((document, variables))
}

/// The GraphQL document and variables of `query`'s summary read: its whole
/// comment count (`totalCommentsCount`) and what its bot entries are counted
/// from ([`bot_entries`]). `None` without a pull-request number.
pub(super) fn summary_read(query: &HistoryItemRequest) -> Option<(String, Value)> {
    let number = gh_get_history_item_query::number(query)?;
    Some((
        document::summary_document(),
        json!({
            "owner": gh_get_history_item_query::owner(query),
            "repo": gh_get_history_item_query::repo(query),
            "number": number,
        }),
    ))
}

/// Result of counting bot-written entries across a summary read's discussion
/// sections ([`bot_entries`]).
pub(super) struct BotEntriesOutcome {
    /// The summary row's `botEntries`, or `None` when no counted section holds
    /// bot entries.
    pub(super) entries: Option<Value>,
    /// `true` when inline review threads held bot comments whose bodies could
    /// not all be read by node id (`botEntries.reviewComments` was dropped
    /// rather than stating an uncounted `chars`).
    pub(super) inline_unread: bool,
}

/// Reads the bodies of `bots` (bot-written inline review comments from a
/// summary's `reviewThreads`) by GraphQL node id in chunks of
/// [`document::MAX_NODES_IDS`], returning the total characters of their shown
/// bodies ([`crate::gh_shared::shown_body::body`]). `None` when any entry lacks a valid
/// id, a request fails or reports GraphQL `errors`, or any requested node comes
/// back null or without a string `body`. A cancelled or timed-out request fails
/// the read.
async fn read_bot_review_comment_bodies(
    source: &Source<'_>,
    bots: &[&Value],
    context: &RequestContext,
) -> Result<Option<usize>, ProviderError> {
    let Some(ids) = bots
        .iter()
        .map(|entry| super::util::str_at(entry, "/id").filter(|id| !id.is_empty()))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    let unique = ids
        .iter()
        .copied()
        .filter(|id| seen.insert(*id))
        .collect::<Vec<_>>();
    let mut bodies = std::collections::HashMap::with_capacity(unique.len());
    for chunk in unique.chunks(document::MAX_NODES_IDS) {
        // `execute_pull_request_graphql` gives `nodes(ids:)` the same in-flight
        // deduplication and pull-request reuse window (`PULL_REQUEST_REUSE_WINDOW`
        // or REST `max-age`) as the summary read itself: GraphQL POST responses
        // carry no HTTP `max-age`, so bare `execute_graphql` would re-fetch on
        // every repeated summary read inside the window, while permanent object
        // pinning would miss a bot editing its comment after the window expires.
        let page = match source
            .execute_pull_request_graphql(
                document::BOT_REVIEW_COMMENT_BODIES_DOCUMENT,
                json!({ "ids": chunk }),
                context,
            )
            .await
        {
            Ok(page) if page.errors.is_empty() => page,
            Ok(_) => return Ok(None),
            Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
            Err(_) => return Ok(None),
        };
        for node in page
            .data
            .as_ref()
            .and_then(|data| data.get("nodes"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(body)) = (
                super::util::str_at(node, "/id"),
                super::util::str_at(node, "/body"),
            ) {
                bodies.insert(id.to_owned(), body.to_owned());
            }
        }
        if chunk.iter().any(|id| !bodies.contains_key(*id)) {
            return Ok(None);
        }
    }
    Ok(ids
        .iter()
        .map(|id| {
            bodies
                .get(*id)
                .map(|body| crate::gh_shared::shown_body::body(body).chars().count())
        })
        .sum())
}

/// What bots and apps wrote in each discussion section of the pull request
/// `pr` (a summary read's GraphQL answer), as the summary row's `botEntries`:
/// per section with any, `count` entries and the `chars` of their bodies as
/// a section read shows them ([`crate::gh_shared::shown_body::body`]). Inline review
/// comments select only `id` and `author` in the summary document, so bot
/// inline bodies are fetched by node id ([`read_bot_review_comment_bodies`]);
/// when that read fails or a node is missing, `reviewComments` is omitted and
/// [`BotEntriesOutcome::inline_unread`] flags the gap. A section GraphQL listed
/// in part (past its first page) also states the entries `counted`, so the
/// count never reads as the whole section's.
pub(super) async fn bot_entries(
    source: &Source<'_>,
    pr: &Value,
    context: &RequestContext,
) -> Result<BotEntriesOutcome, ProviderError> {
    fn entries(connection: &Value) -> &[Value] {
        connection
            .get("nodes")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }
    let total = |connection: &Value| connection.get("totalCount").and_then(Value::as_u64);
    // The REST rule (`util::is_bot`) on GraphQL's author.
    let is_bot = |entry: &&Value| {
        super::util::str_at(entry, "/author/__typename") == Some("Bot")
            || super::util::str_at(entry, "/author/login")
                .is_some_and(|login| login.ends_with("[bot]"))
    };
    let threads = entries(&pr["reviewThreads"]);
    let inline = threads
        .iter()
        .flat_map(|thread| entries(&thread["comments"]))
        .collect::<Vec<_>>();
    // Known only when every thread is listed, each with its own count:
    // else the section holds more than was counted.
    let inline_total = threads
        .iter()
        .map(|thread| total(&thread["comments"]))
        .sum::<Option<u64>>()
        .filter(|_| total(&pr["reviewThreads"]) == Some(threads.len() as u64));
    let mut sections = serde_json::Map::new();
    let mut inline_unread = false;
    for (section, key) in [
        (Section::Comments, "comments"),
        (Section::ReviewComments, ""),
        (Section::Reviews, "reviews"),
    ] {
        let (listed, section_total) = match section {
            Section::ReviewComments => (inline.clone(), inline_total),
            _ => (entries(&pr[key]).iter().collect(), total(&pr[key])),
        };
        let bots = listed.iter().copied().filter(is_bot).collect::<Vec<_>>();
        if bots.is_empty() {
            continue;
        }
        let chars = if section == Section::ReviewComments {
            let Some(chars) = read_bot_review_comment_bodies(source, &bots, context).await? else {
                inline_unread = true;
                continue;
            };
            chars
        } else {
            bots.iter()
                .map(|entry| {
                    super::util::str_at(entry, "/body").map_or(0, |body| {
                        crate::gh_shared::shown_body::body(body).chars().count()
                    })
                })
                .sum::<usize>()
        };
        let mut counts = json!({"count": bots.len(), "chars": chars});
        // Listed in part: the counts cover only the entries examined.
        if section_total != Some(listed.len() as u64) {
            counts["counted"] = json!(listed.len());
        }
        sections.insert(section.to_string(), counts);
    }
    Ok(BotEntriesOutcome {
        entries: (!sections.is_empty()).then_some(Value::Object(sections)),
        inline_unread,
    })
}

/// A batch row GraphQL can serve: what its own read would send, and what
/// the batch's aliased read selects for it (a first page, or with no
/// `wants` a summary's whole comment count).
pub struct PullRequestWarm {
    wants: Option<GraphqlWants>,
    owner: String,
    repo: String,
    number: u64,
    document: String,
    variables: Value,
}

impl PullRequestWarm {
    /// The row of `query` (a validated `ghGetHistoryItem` row) when it reads
    /// a pull request's first page by GraphQL ([`graphql_complete_collection_eligible`]).
    pub fn of(query: &Value) -> Option<Self> {
        let query = HistoryItemRequest::from_row(query).ok()?;
        let summary = gh_get_history_item_query::operation(&query) == ItemOperation::PullRequest
            && query.sections().has(Section::Stats);
        let (wants, (document, variables)) = if graphql_complete_collection_eligible(&query) {
            let wants = GraphqlWants::of(&query);
            (Some(wants), first_page_read(&query, wants)?)
        } else if summary {
            (None, summary_read(&query)?)
        } else {
            return None;
        };
        Some(Self {
            wants,
            owner: gh_get_history_item_query::owner(&query).to_owned(),
            repo: gh_get_history_item_query::repo(&query).to_owned(),
            number: gh_get_history_item_query::number(&query)?,
            document,
            variables,
        })
    }

    /// Whether `other` sends the same read.
    pub fn same_read(&self, other: &Self) -> bool {
        self.document == other.document && self.variables == other.variables
    }
}

/// Reads every row's first page in one aliased GraphQL request and records
/// each alias's part in `memo` as that row's own read's answer: what its
/// [`graphql_pull_request`] then receives with nothing sent. An error
/// naming an alias goes to that row's answer, as its own read would get it
/// (the row then leaves what it names to REST); an error naming no alias,
/// or a failed request, records nothing and each row asks for itself.
pub async fn warm_pull_requests(
    transport: &octocode_github::GitHubTransport,
    rows: &[PullRequestWarm],
    memo: &octocode_github::RefMemo,
    context: &RequestContext,
) {
    // Not gated on quota coverage: the rows read GraphQL on their own when it
    // is available, so one aliased request is never more than they would send.
    if rows.len() < 2
        || context.resolved_credential().is_none()
        || !transport.graphql_available(context)
    {
        return;
    }
    // A row with a fresh answer should read it through the usual path,
    // which records its age and evidence. A single miss asks for itself.
    let rows = rows
        .iter()
        .filter(|row| {
            !transport.answers_pull_request_unasked(&row.document, &row.variables, context)
        })
        .collect::<Vec<_>>();
    if rows.len() < 2 {
        return;
    }
    let wants = rows.iter().map(|row| row.wants).collect::<Vec<_>>();
    let document = document::pull_requests_document(&wants);
    let mut variables = json!({});
    for (at, row) in rows.iter().enumerate() {
        variables[format!("owner{at}")] = json!(row.owner);
        variables[format!("repo{at}")] = json!(row.repo);
        variables[format!("number{at}")] = json!(row.number);
        if let Some(wants) = &row.wants {
            for (variable, first) in document::pull_request_document(wants).1 {
                variables[format!("{variable}{at}")] = json!(first);
            }
        }
    }
    let Ok(page) = transport
        .execute_graphql(&document, variables, context)
        .await
    else {
        return;
    };
    if page.restricted {
        return;
    }
    let alias_of = |error: &GraphQlError| {
        error
            .path
            .first()
            .and_then(Value::as_str)
            .and_then(|alias| alias.strip_prefix('r'))
            .and_then(|at| at.parse::<usize>().ok())
            .filter(|at| *at < rows.len())
    };
    if page.errors.iter().any(|error| alias_of(error).is_none()) {
        return;
    }
    let mut data = page.data.unwrap_or(Value::Null);
    for (at, row) in rows.iter().enumerate() {
        let errors = page
            .errors
            .iter()
            .filter(|error| alias_of(error) == Some(at))
            .map(|error| {
                let mut path = error.path.clone();
                path[0] = json!("repository");
                json!({
                    "message": error.message,
                    "type": error.error_type,
                    "path": path,
                    "extensions": error.extensions,
                })
            })
            .collect::<Vec<_>>();
        let repository = data
            .get_mut(format!("r{at}"))
            .map(Value::take)
            .unwrap_or(Value::Null);
        let mut answer = json!({ "data": { "repository": repository } });
        if !errors.is_empty() {
            answer["errors"] = json!(errors);
        }
        memo.record_pull_request(
            &json!({ "query": row.document, "variables": row.variables }),
            octocode_github::ResponsePage {
                status: 200,
                headers: Default::default(),
                body: answer.to_string().into(),
                next: None,
                redirected: false,
            },
        );
    }
}

/// Fetch the PR and its wanted collections in one GraphQL request, then
/// read on from each connection's end cursor until its first page is held.
/// `None` leaves the whole read to REST: GraphQL is unavailable for this
/// endpoint, or it answered without a pull request every field can trust.
/// REST then returns the same rows, so the transport choice is not part of
/// the answer.
pub(super) async fn graphql_pull_request(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<Option<GraphqlPr>, ProviderError> {
    if !source.graphql_available(context) {
        return Ok(None);
    }
    // A complete inventory is enough to filter or page locally. On a cold
    // scoped read keep REST's parallel plan. A text search needs patches.
    let reuse_inventory = !graphql_complete_collection_eligible(query);
    let mut wants = GraphqlWants::of(query);
    if reuse_inventory {
        if wants.sections != super::Sections::of([Section::Files])
            || gh_get_history_item_query::review_path(query).is_some()
            || super::text::needle(query).is_some()
        {
            return Ok(None);
        }
        wants.files = true;
    }
    let Some((document, variables)) = first_page_read(query, wants) else {
        return Ok(None);
    };
    if reuse_inventory && !source.answers_pull_request_unasked(&document, &variables, context) {
        return Ok(None);
    }
    let mut page = source
        .execute_pull_request_graphql(&document, variables.clone(), context)
        .await?;
    let mut pr = page
        .data
        .as_mut()
        .and_then(|value| value.pointer_mut("/repository/pullRequest"))
        .map(Value::take)
        .unwrap_or(Value::Null);
    if pr.is_null() {
        return Ok(None);
    }
    // A prefix cannot prove a filtered count or an absence. Require an
    // explicit end and matching total before considering a saved inventory.
    if reuse_inventory
        && (!page.errors.is_empty()
            || pr.pointer("/files/pageInfo/hasNextPage") != Some(&Value::Bool(false))
            || !pr
                .pointer("/files/nodes")
                .and_then(Value::as_array)
                .is_some_and(|nodes| pr["changedFiles"].as_u64() == Some(nodes.len() as u64)))
    {
        return Ok(None);
    }
    let collection_page = gh_get_history_item_query::collection_page_size(query);
    let file_page = super::inventory::file_page_size(query, false);
    // Each wanted connection, the nodes its first page needs, and the
    // pages REST would read at most.
    let plans = [
        (&FILES, wants.files, file_page, MAX_FILE_BATCHES),
        (
            &DISCUSSION,
            wants.discussion,
            collection_page,
            MAX_COLLECTION_BATCHES,
        ),
        (
            &REVIEWS,
            wants.reviews,
            collection_page,
            MAX_COLLECTION_BATCHES,
        ),
        (
            &COMMITS,
            wants.commits,
            collection_page,
            MAX_PR_COMMIT_BATCHES,
        ),
    ];
    // An error beside the data nulls what its path names. Inside a wanted
    // connection it leaves only that connection to REST; anywhere else (a
    // header field, the labels, the pull request itself) no GraphQL field
    // can be trusted, and REST serves the whole read.
    let in_connection = |error: &GraphQlError| {
        error_field(error).is_some_and(|field| {
            plans
                .iter()
                .any(|(connection, wanted, ..)| *wanted && connection.key == field)
        })
    };
    if !page.errors.iter().all(in_connection) {
        return Ok(None);
    }
    // GraphQL serves section reads only, whose row names the pull request
    // and its commits: the labels are the summary read's (REST), so no
    // further label page is read here.
    // A connection GraphQL answered with `errors[]` is left to REST, which
    // reads it whole: the rows, and any limit REST meets, are REST's, so
    // GraphQL's errors are not part of the answer.
    let mut states = [GraphqlCollection::Unused; 4];
    for (slot, (connection, wanted, need, max_pages)) in states.iter_mut().zip(plans) {
        if !wanted {
            continue;
        }
        if page
            .errors
            .iter()
            .any(|error| error_field(error) == Some(connection.key))
        {
            // Its nodes are untrusted: REST reads the connection whole.
            *slot = GraphqlCollection::Incomplete;
            continue;
        }
        // A connection can be complete by count while its representation omits
        // selected metadata. Keep the header and other connections; REST fills it.
        let metadata_complete =
            |pr: &Value| connection.key != FILES.key || files_have_complete_metadata(pr);
        if !metadata_complete(&pr) {
            *slot = GraphqlCollection::Incomplete;
            continue;
        }
        *slot = read_on(
            source,
            context,
            &variables,
            &mut pr,
            connection,
            (need, max_pages),
        )
        .await?;
        if !metadata_complete(&pr) {
            *slot = GraphqlCollection::Incomplete;
        }
    }
    let [files, discussion, reviews, commits] = states;
    if reuse_inventory && files != GraphqlCollection::Complete {
        return Ok(None);
    }
    // Redacted whole, before any row is mapped, filtered or windowed.
    source.redact_bodies(&mut pr)?;
    Ok(Some(GraphqlPr {
        files,
        discussion,
        reviews,
        commits,
        raw: map_graphql_pr_metadata(&pr),
        source: pr,
    }))
}

/// Read `connection` on from its end cursor, appending every page's nodes
/// to `pr`, until it ends, `need` nodes are held, or `max_pages` pages were
/// read (`(need, max_pages)`); then its state. A connection the PR counts is
/// never read on: REST reads the rest in one wave ([`Connection::total`]). A
/// continuation that fails (other than by cancellation or timeout) leaves
/// the connection to REST, as does one answered with `errors[]`, which is
/// not appended.
async fn read_on(
    source: &Source<'_>,
    context: &RequestContext,
    variables: &Value,
    pr: &mut Value,
    connection: &Connection,
    (need, max_pages): (usize, usize),
) -> Result<GraphqlCollection, ProviderError> {
    let mut pages = 1;
    loop {
        let state = graphql_collection_state(pr, connection.key);
        let held = &pr[connection.key];
        if state == GraphqlCollection::Complete || held.is_null() {
            return Ok(state);
        }
        if held["nodes"].as_array().map_or(0, Vec::len) >= need {
            return Ok(GraphqlCollection::Partial);
        }
        if connection
            .total
            .is_some_and(|total| pr.pointer(total).is_some_and(Value::is_u64))
        {
            return Ok(GraphqlCollection::Incomplete);
        }
        let Some(cursor) = held
            .pointer("/pageInfo/endCursor")
            .and_then(Value::as_str)
            .filter(|_| pages < max_pages)
            .map(str::to_owned)
        else {
            return Ok(GraphqlCollection::Incomplete);
        };
        let mut next = variables.clone();
        next[connection.variable] = json!(CONNECTION_PAGE);
        next["after"] = json!(cursor);
        let mut answer = match source
            .execute_pull_request_graphql(&connection.continuation_document(), next, context)
            .await
        {
            Ok(answer) => answer,
            Err(error) if error.is_cancelled_or_timed_out() => {
                return Err(error);
            }
            Err(_) => return Ok(GraphqlCollection::Incomplete),
        };
        if !answer.errors.is_empty() {
            return Ok(GraphqlCollection::Incomplete);
        }
        let Some(page) = answer
            .data
            .as_mut()
            .and_then(|data| {
                data.pointer_mut(&format!("/repository/pullRequest/{}", connection.key))
            })
            .filter(|page| page.is_object())
        else {
            return Ok(GraphqlCollection::Incomplete);
        };
        let nodes = match page.get_mut("nodes").map(Value::take) {
            Some(Value::Array(nodes)) if !nodes.is_empty() => nodes,
            _ => return Ok(GraphqlCollection::Incomplete),
        };
        let held = &mut pr[connection.key];
        if let Some(list) = held.get_mut("nodes").and_then(Value::as_array_mut) {
            list.extend(nodes);
        }
        held["pageInfo"] = page["pageInfo"].take();
        pages += 1;
    }
}
