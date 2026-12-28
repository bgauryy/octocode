//! What closed an issue: the pull request or commit GitHub names as the
//! closer of its last close, each close and reopen, the pull requests linked
//! to it, and the fix read they lead to.
//!
//! A link is a declaration, not a cause: GitHub lists a pull request that
//! says it fixes the issue whether or not it did (vitejs/vite#23670 was
//! closed by hand as a duplicate minutes before its linked one merged), so
//! only the close event names the closer.
use crate::gh_get_history_item::HistoryItemRequest;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::graphql::actor_login;
use crate::gh_get_history_item::util::str_at;
use crate::gh_shared::dates::utc_value;
use crate::gh_shared::ensure_calls;
use octocode_contract_types::{GhGetHistoryItemQuery, GhSearchHistoryQuery};
use octocode_github::{GitHubTransport, GraphQlError, RequestContext};
use octocode_runtime_base::response::result::wire_query;
use octocode_runtime_base::response::result::{Continuation, remove_nulls};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

/// The closing read of one page of the issue's closing references, with
/// `$events` selected beside them.
macro_rules! closing_document {
    ($events:literal) => {
        concat!(
            "query($owner:String!,$repo:String!,$number:Int!,$first:Int!,$after:String){ repository(owner:$owner,name:$repo){ issue(number:$number){ ",
            $events,
            "closedByPullRequestsReferences(first:$first,after:$after,includeClosedPrs:true){ totalCount pageInfo{ hasNextPage endCursor } nodes{ number state mergedAt additions deletions changedFiles repository{ nameWithOwner } } } } } }"
        )
    };
}

/// One page of the closing-reference lookup: `first` is GitHub's page
/// maximum, `after` the previous page's end cursor (null on the first).
pub(in crate::gh_get_history_item) const CLOSING_REFERENCES_DOCUMENT: &str = closing_document!("");

/// The first page, in the same request as the issue's latest 100 close and
/// reopen events (`last:100`, oldest first): when, by whom, why, and the
/// commit or pull request that closed it.
pub(in crate::gh_get_history_item) const CLOSING_FIRST_DOCUMENT: &str = closing_document!(
    "timelineItems(itemTypes:[CLOSED_EVENT,REOPENED_EVENT],last:100){ totalCount nodes{ __typename ... on ClosedEvent{ createdAt stateReason actor{ login __typename } closer{ __typename ... on Commit{ oid repository{ nameWithOwner } } ... on PullRequest{ number state mergedAt additions deletions changedFiles repository{ nameWithOwner } } } } ... on ReopenedEvent{ createdAt actor{ login __typename } } } } "
);

/// One pull request: its public `closedBy` row and whether its whole diff
/// fits one patch read.
pub(super) struct ClosingPr {
    pub(super) row: Value,
    small: bool,
    /// The repository GitHub names the pull request in (`owner/repo`); a
    /// fix in another repository is named there on its row and its read.
    repository: Option<(String, String)>,
}

impl ClosingPr {
    /// How a sentence names it: `#5 (merged 2026-01-03T00:00:00Z)`, by its
    /// repository where that is not the issue's.
    fn named(&self) -> String {
        let repository = self
            .repository
            .as_ref()
            .map_or_else(String::new, |(owner, repo)| format!("{owner}/{repo}"));
        let state = match str_at(&self.row, "/mergedAt") {
            Some(merged_at) => format!("merged {merged_at}"),
            None => str_at(&self.row, "/state").unwrap_or_default().to_owned(),
        };
        format!("{repository}#{} ({state})", self.row["number"])
    }

    /// Whether it may hold the fix: it merged, or it still can on an issue
    /// that is open. One closed without merging only declared a fix.
    fn could_fix(&self, issue_closed: bool) -> bool {
        match str_at(&self.row, "/state") {
            Some("merged") => true,
            Some("open") => !issue_closed,
            _ => self.row.get("mergedAt").is_some(),
        }
    }

    fn is(&self, other: &Self) -> bool {
        self.row["number"] == other.row["number"] && self.repository == other.repository
    }
}

/// What GitHub names as the closer of the issue's last close.
enum Closer {
    PullRequest(ClosingPr),
    Commit(CommitCloser),
}

/// The commit whose push made the issue's last close: its `closedBy` row,
/// named in its own repository when that is not the issue's.
struct CommitCloser {
    row: Value,
}

/// What the closing read could not show: GitHub withheld it from the token
/// (`errors[]` beside the data, or a nulled node).
#[derive(Default)]
struct Withheld {
    /// Linked pull requests nulled in the answer.
    pull_requests: usize,
    /// An error named the closing references: some closer may be missing
    /// even where no node was nulled.
    references: bool,
    /// An error named the close and reopen events, or nulled one.
    events: bool,
}

/// What one closing read returned: the linked pull requests (merged first),
/// how many were read, GitHub's total when more exist than that, the closer,
/// each close and reopen, and what was withheld.
pub(super) struct ClosingReferences {
    /// The linked pull requests; after [`Self::closers`], without the closer.
    linked: Vec<ClosingPr>,
    pub(super) listed: usize,
    /// GitHub linked pull requests, and none of them is, or could be, the
    /// fix, nor is a closer known: the fix is not known from the links.
    unsettled: bool,
    pub(super) bounded_total: Option<u64>,
    /// The closer of the last close, kept while the issue is closed.
    closer: Option<Closer>,
    /// Close and reopen transitions, oldest first.
    events: Vec<Value>,
    /// GitHub's count of the transitions, when more exist than were read.
    events_total: Option<u64>,
    withheld: Withheld,
}

impl ClosingReferences {
    /// The linked pull requests `linked` alone: no closer, no events,
    /// nothing withheld.
    fn linked(linked: Vec<ClosingPr>) -> Self {
        Self {
            listed: linked.len(),
            linked,
            unsettled: false,
            bounded_total: None,
            closer: None,
            events: Vec::new(),
            events_total: None,
            withheld: Withheld::default(),
        }
    }

    /// The closer told apart from the links: an open issue has none, and a
    /// linked pull request that is the closer is stated as that alone.
    pub(super) fn closers(mut self, issue_closed: bool) -> Self {
        let held = !self.linked.is_empty();
        if !issue_closed {
            self.closer = None;
        }
        if let Some(Closer::PullRequest(closer)) = &self.closer {
            self.linked.retain(|pr| !pr.is(closer));
        }
        self.unsettled = held
            && self.closer.is_none()
            && !self.linked.iter().any(|pr| pr.could_fix(issue_closed));
        self
    }

    /// The pull request the fix lead reads: the closer, else the first
    /// linked one that merged or, while the issue is open, still can.
    fn fix(&self, issue_closed: bool) -> Option<&ClosingPr> {
        match &self.closer {
            Some(Closer::PullRequest(closer)) => Some(closer),
            _ => self.linked.iter().find(|pr| pr.could_fix(issue_closed)),
        }
    }

    /// The `closedBy` rows: the closer, when GitHub names one.
    pub(super) fn rows(&self) -> Vec<Value> {
        self.closer
            .iter()
            .map(|closer| match closer {
                Closer::PullRequest(pr) => pr.row.clone(),
                Closer::Commit(commit) => commit.row.clone(),
            })
            .collect()
    }

    /// The linked pull requests that are not the closer, named with their
    /// state: a reader takes a bare link for the fix.
    pub(super) fn linked_note(&self, issue_closed: bool) -> Option<String> {
        let linked = self.linked.iter().map(ClosingPr::named).collect::<Vec<_>>();
        let told_apart = if issue_closed {
            ", none named by GitHub as what closed this issue"
        } else {
            ""
        };
        (!linked.is_empty())
            .then(|| format!("Linked pull requests{told_apart}: {}.", linked.join(", ")))
    }

    /// Each close and reopen, oldest first, when the issue changed state
    /// more than once, or when its one close names no closer: the event then
    /// holds who closed it. A close with a closer is stated by `closedAt`,
    /// `stateReason` and `closedBy`.
    pub(super) fn state_events(&self) -> Option<Value> {
        let told = match self.events.len() {
            0 => true,
            1 => self.closer.is_some(),
            _ => false,
        };
        (!told).then(|| Value::Array(self.events.clone()))
    }

    /// The warnings for what GitHub withheld from the token; empty when the
    /// closing record is whole. A withheld closer leads to the related
    /// search ([`attach_fix_leads`]).
    pub(super) fn withheld_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        let withheld = &self.withheld;
        let part = match withheld.pull_requests {
            0 => withheld
                .references
                .then(|| "part of this issue's linked pull requests".to_owned()),
            1 => Some("1 linked pull request".to_owned()),
            count => Some(format!("{count} linked pull requests")),
        };
        if let Some(part) = part {
            // A known closer is whole; without one, the close may be theirs.
            let effect = if self.closer.is_some() {
                "not named here"
            } else {
                "what closed it may be among them"
            };
            warnings.push(format!(
                "GitHub withheld {part} from this token (access or SAML): {effect}; the related search lists pull requests that name this issue."
            ));
        }
        if withheld.events {
            warnings.push(
                "GitHub withheld some of this issue's close and reopen events from this token: stateEvents and closedBy may be missing.".to_owned(),
            );
        }
        warnings
    }

    /// The bound of a listed `stateEvents`: GitHub holds more transitions
    /// than the read lists (the latest ones).
    pub(super) fn events_bound(&self) -> Option<String> {
        let total = self.events_total?;
        (self.events.len() > 1).then(|| {
            format!(
                "stateEvents lists the latest {} of {total} close and reopen events.",
                self.events.len()
            )
        })
    }
}

/// The closer of the issue's last close, its close and reopen events and
/// the pull requests GitHub links to it, merged first, from one GraphQL
/// request (and one more per further page of links);
/// [`ClosingReferences::closers`] tells the closer from the links. `None` when GraphQL is unavailable or failed (the caller
/// falls back to search); no rows when none are linked.
pub(super) async fn closing_pull_requests(
    transport: &GitHubTransport,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Option<ClosingReferences> {
    let (owner, repo) = (
        gh_get_history_item_query::owner(query),
        gh_get_history_item_query::repo(query),
    );
    let answer = closing_answer(transport, query, context).await?;
    let references_errored = answer.errored("closedByPullRequestsReferences");
    let events_errored = answer.errored("timelineItems");
    let ClosingAnswer {
        references,
        timeline,
        ..
    } = answer;
    // A connection missing with no error naming it is no answer: as if
    // GraphQL had failed.
    let references = match references {
        Some(references) => references,
        None if references_errored => json!({}),
        None => return None,
    };
    let more = references
        .pointer("/pageInfo/hasNextPage")
        .and_then(Value::as_bool)
        == Some(true);
    let nodes = references
        .get("nodes")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut prs = map_closing_pull_requests(nodes);
    name_other_repositories(&mut prs, owner, repo);
    let listed = u64::try_from(prs.len()).unwrap_or(u64::MAX);
    let timeline = timeline.as_ref();
    let events = timeline
        .and_then(|timeline| timeline.get("nodes"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut closing = ClosingReferences::linked(prs);
    closing.bounded_total = more.then(|| {
        references
            .get("totalCount")
            .and_then(Value::as_u64)
            .map_or(listed, |total| total.max(listed))
    });
    closing.closer = events.last().and_then(|last| closer(last, owner, repo));
    closing.events = events.iter().filter_map(state_event).collect();
    closing.events_total = timeline
        .and_then(|timeline| timeline.get("totalCount"))
        .and_then(Value::as_u64)
        .filter(|&total| total > u64::try_from(events.len()).unwrap_or(u64::MAX));
    closing.withheld = Withheld {
        pull_requests: nodes.iter().filter(|node| node.is_null()).count(),
        references: references_errored,
        events: events_errored || events.iter().any(Value::is_null),
    };
    Some(closing)
}

/// The closing read as GitHub answered it: the closing references (every
/// page, read on from its cursor), the first page's close and reopen
/// events, and the issue fields its `errors[]` name.
struct ClosingAnswer {
    references: Option<Value>,
    timeline: Option<Value>,
    errored: Vec<String>,
}

impl ClosingAnswer {
    fn errored(&self, field: &str) -> bool {
        self.errored.iter().any(|name| name == field)
    }
}

/// The issue's closing references and events within the request's
/// deadline. A later page that fails keeps the pages before it, with
/// `hasNextPage` still true (the bound is disclosed). `None` when GraphQL
/// is unavailable or its first page failed.
async fn closing_answer(
    transport: &GitHubTransport,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Option<ClosingAnswer> {
    if !transport.graphql_available(context) {
        return None;
    }
    let mut variables = json!({
        "owner": gh_get_history_item_query::owner(query),
        "repo": gh_get_history_item_query::repo(query),
        "number": gh_get_history_item_query::number(query)?,
        "first": octocode_github::MAX_PER_PAGE,
        "after": null});
    let (mut issue, mut errored) =
        page_of(transport, CLOSING_FIRST_DOCUMENT, &variables, context).await?;
    let timeline = take_object(&mut issue, "timelineItems");
    let mut references = take_object(&mut issue, "closedByPullRequestsReferences");
    if let Some(held) = references.as_mut() {
        let mut seen = std::collections::HashSet::new();
        while held.pointer("/pageInfo/hasNextPage") == Some(&Value::Bool(true)) {
            let Some(cursor) = held
                .pointer("/pageInfo/endCursor")
                .and_then(Value::as_str)
                .filter(|cursor| !cursor.is_empty())
                .map(str::to_owned)
            else {
                break;
            };
            if !seen.insert(cursor.clone()) {
                break;
            }
            variables["after"] = Value::String(cursor);
            let Some((mut page, more_errored)) =
                page_of(transport, CLOSING_REFERENCES_DOCUMENT, &variables, context).await
            else {
                break;
            };
            errored.extend(more_errored);
            let Some(mut next) = take_object(&mut page, "closedByPullRequestsReferences") else {
                break;
            };
            if next
                .pointer("/pageInfo/endCursor")
                .and_then(Value::as_str)
                .is_some_and(|end| seen.contains(end))
            {
                break;
            }
            let nodes = next.get_mut("nodes").map(Value::take);
            if let (Some(list), Some(Value::Array(nodes))) =
                (held.get_mut("nodes").and_then(Value::as_array_mut), nodes)
            {
                list.extend(nodes);
            }
            held["pageInfo"] = next["pageInfo"].take();
        }
    }
    Some(ClosingAnswer {
        references,
        timeline,
        errored,
    })
}

/// `issue[key]` taken out, when it is an object.
fn take_object(issue: &mut Value, key: &str) -> Option<Value> {
    issue.get_mut(key).map(Value::take).filter(Value::is_object)
}

/// One page of the closing read: the issue GitHub answered, and the issue
/// fields its `errors[]` name. `None` when the read failed or answered no
/// issue.
async fn page_of(
    transport: &GitHubTransport,
    document: &str,
    variables: &Value,
    context: &RequestContext,
) -> Option<(Value, Vec<String>)> {
    let page = transport
        .execute_live_graphql(document, variables.clone(), context)
        .await
        .ok()?;
    let errored = page
        .errors
        .iter()
        .filter_map(issue_field)
        .map(str::to_owned)
        .collect();
    let issue = page
        .data?
        .pointer_mut("/repository/issue")
        .map(Value::take)
        .filter(Value::is_object)?;
    Some((issue, errored))
}

/// The issue field an error nulled (part of): the response key under
/// `repository.issue`, `None` for an error outside the issue.
fn issue_field(error: &GraphQlError) -> Option<&str> {
    match error.path.as_slice() {
        [
            Value::String(repository),
            Value::String(issue),
            Value::String(field),
            ..,
        ] if repository == "repository" && issue == "issue" => Some(field),
        _ => None,
    }
}

/// One close or reopen event as a `stateEvents` row: `event`, `at`, `by`,
/// a close's `stateReason` (GitHub's enum, lowercased as REST spells it)
/// and its closer (`commitSha` or `pullRequest`). `None` for a node that
/// is neither (a nulled one).
fn state_event(node: &Value) -> Option<Value> {
    let event = match str_at(node, "/__typename")? {
        "ClosedEvent" => "closed",
        "ReopenedEvent" => "reopened",
        _ => return None,
    };
    let closer = |kind: &str| (str_at(node, "/closer/__typename") == Some(kind)).then_some(());
    let mut row = json!({
        "event": event,
        "at": utc_value(node.get("createdAt")),
        "by": actor_login(node, "actor"),
        "stateReason": str_at(node, "/stateReason").map(str::to_ascii_lowercase),
        "commitSha": closer("Commit").and_then(|()| str_at(node, "/closer/oid")),
        "pullRequest": closer("PullRequest")
            .and_then(|()| node.pointer("/closer/number"))
            .and_then(Value::as_u64)
            .filter(|&number| number >= 1),
    });
    remove_nulls(&mut row);
    Some(row)
}

/// What made the close `event`: a pull request whose merge did, or the commit
/// whose push did; `None` when a person (or an app) closed it by hand, or
/// `event` is no close.
fn closer(event: &Value, owner: &str, repo: &str) -> Option<Closer> {
    if str_at(event, "/__typename") != Some("ClosedEvent") {
        return None;
    }
    let named = event.get("closer")?;
    if str_at(named, "/__typename") != Some("PullRequest") {
        return commit_closer(event, owner, repo).map(Closer::Commit);
    }
    let mut pr = map_closing_pull_requests(std::slice::from_ref(named));
    name_other_repositories(&mut pr, owner, repo);
    pr.pop().map(Closer::PullRequest)
}

/// The commit whose push made the close `event`, as a `closedBy` row
/// (`{commitSha}`, with `owner`/`repo` when it lives in another repository
/// than the issue's `owner`/`repo`); `None` when another kind of closer, or
/// none, closed it.
fn commit_closer(event: &Value, owner: &str, repo: &str) -> Option<CommitCloser> {
    if str_at(event, "/__typename") != Some("ClosedEvent")
        || str_at(event, "/closer/__typename") != Some("Commit")
    {
        return None;
    }
    let sha = str_at(event, "/closer/oid").filter(|sha| !sha.is_empty())?;
    let mut row = json!({"commitSha": sha});
    if let Some((other_owner, other_repo)) = str_at(event, "/closer/repository/nameWithOwner")
        .and_then(|name| name.split_once('/'))
        .filter(|(other_owner, other_repo)| {
            !(other_owner.eq_ignore_ascii_case(owner) && other_repo.eq_ignore_ascii_case(repo))
        })
    {
        row["owner"] = json!(other_owner);
        row["repo"] = json!(other_repo);
    }
    Some(CommitCloser { row })
}

/// Pull requests as `closedBy` rows, merged first. A node whose
/// number is not a valid one (GitHub numbers start at 1), or one GitHub
/// nulled, names no pull request: it yields no row and no lead.
fn map_closing_pull_requests(nodes: &[Value]) -> Vec<ClosingPr> {
    let mut prs = nodes
        .iter()
        .filter_map(|node| {
            let number = node
                .get("number")
                .and_then(Value::as_u64)
                .filter(|&n| n >= 1)?;
            let mut row = json!({
                "number": number,
                "state": str_at(node, "/state").unwrap_or("closed").to_ascii_lowercase(),
                "mergedAt": node.get("mergedAt").filter(|v| !v.is_null())});
            remove_nulls(&mut row);
            let count = |key: &str| node.get(key).and_then(Value::as_u64);
            let small = crate::gh_get_history_item::pr_menu::is_small_pr(
                count("additions"),
                count("deletions"),
                count("changedFiles"),
            );
            let repository = str_at(node, "/repository/nameWithOwner")
                .and_then(|name| name.split_once('/'))
                .map(|(owner, repo)| (owner.to_owned(), repo.to_owned()));
            Some(ClosingPr {
                row,
                small,
                repository,
            })
        })
        .collect::<Vec<_>>();
    // Stable: merged first, otherwise GitHub's order.
    prs.sort_by_key(|pr| pr.row.get("mergedAt").is_none());
    prs
}

/// A pull request in another repository than the issue's is named
/// by its `owner`/`repo` on its row: a bare number would read as the
/// issue's repository. One in the issue's repository (any case) keeps the
/// row's number alone, and its read the issue's repository.
fn name_other_repositories(prs: &mut [ClosingPr], owner: &str, repo: &str) {
    for pr in prs {
        let same = pr
            .repository
            .as_ref()
            .is_none_or(|(other_owner, other_repo)| {
                other_owner.eq_ignore_ascii_case(owner) && other_repo.eq_ignore_ascii_case(repo)
            });
        if same {
            pr.repository = None;
        } else if let Some((other_owner, other_repo)) = &pr.repository
            && let Some(row) = pr.row.as_object_mut()
        {
            row.insert("owner".into(), json!(other_owner));
            row.insert("repo".into(), json!(other_repo));
        }
    }
}

/// The fix leads of a closed or linked issue, ahead of its other leads: a
/// related read opens the closer, else the first linked pull request that
/// may hold the fix ([`ClosingReferences::fix`]); with no closing
/// information (`None`: GraphQL unavailable, or links that hold no fix) a
/// closed issue offers the keyword search, as does a
/// read whose closers GitHub withheld in part (the search finds the ones
/// the token can read). The row needs that search where a closer may be
/// missing from it. A closing commit is its own lead: `closedBy`
/// states its `commitSha`.
pub(super) fn attach_fix_leads(
    out: &mut Value,
    query: &HistoryItemRequest,
    closing: Option<&ClosingReferences>,
    closed: bool,
) {
    // A closer the read does not show: the row needs the search that lists it.
    let unseen = closing
        .is_none_or(|closing| closing.withheld.pull_requests > 0 || closing.withheld.references);
    let mut leads = Vec::new();
    if let Some(pr) = closing.and_then(|closing| closing.fix(closed)) {
        leads.extend(read_pull_request(query, pr));
    }
    let unsettled = closing.is_none_or(|closing| closing.unsettled);
    if (closed && unsettled) || (unseen && closing.is_some()) {
        leads.extend(find_pull_request(query).map(|(name, call)| {
            if unseen {
                (
                    name,
                    octocode_runtime_base::response::result::required_call(call),
                )
            } else {
                (name, call)
            }
        }));
    }
    if leads.is_empty() {
        return;
    }
    ensure_calls(out);
    // Related fix evidence precedes optional discussion exploration.
    if let Some(calls) = out["calls"].as_object_mut() {
        for (at, (name, call)) in leads.into_iter().enumerate() {
            calls.shift_insert(at, name.to_owned(), call);
        }
    }
}

/// The read of a pull request. A small fix reads whole in one call: its
/// patches are the evidence (the row already links it to the issue). A larger one names its files, beside its description, so the
/// review can pick patches.
fn read_pull_request(query: &HistoryItemRequest, pr: &ClosingPr) -> Option<(&'static str, Value)> {
    let (owner, repo) = pr.repository.as_ref().map_or_else(
        || {
            (
                gh_get_history_item_query::owner(query),
                gh_get_history_item_query::repo(query),
            )
        },
        |(owner, repo)| (owner.as_str(), repo.as_str()),
    );
    let read = wire_query::<GhGetHistoryItemQuery>(json!({
        "operation":"pullRequest","owner":owner,"repo":repo,
        "number":pr.row["number"],
        "sections": if pr.small { json!(["patches"]) } else { json!(["body", "files"]) }}))?;
    Some(("readPullRequest", Continuation::related_query(read).build()))
}

/// The keyword search for pull requests that name the issue's number.
fn find_pull_request(query: &HistoryItemRequest) -> Option<(&'static str, Value)> {
    let search = wire_query::<GhSearchHistoryQuery>(json!({
        "operation":"pullRequest",
        "owner":gh_get_history_item_query::owner(query),
        "repo":gh_get_history_item_query::repo(query),
        "keywords":[gh_get_history_item_query::number(query).unwrap_or_default().to_string()]}))?;
    Some((
        "findPullRequest",
        Continuation::related_query(search).build(),
    ))
}
