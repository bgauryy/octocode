//! Operation-independent projections of the generated canonical history query.
use super::{GhSearchHistoryQuery, HistoryOperation};
use octocode_contract_types::{DateRange, GhSearchHistoryQueryPullRequest};
use octocode_engine::num::saturating_usize;
use octocode_tools_shared::variant_field::variant_field;

/// Binds `$row` to the query struct of every pull-request, issue and commit
/// operation: the ones with `fields`; `$other` answers for the rest.
macro_rules! each_query {
    ($query:expr, $row:ident => $body:expr, else => $other:expr) => {
        variant_field!($query, each [
            GhSearchHistoryQuery::PullRequest, GhSearchHistoryQuery::Issue,
            GhSearchHistoryQuery::CommitKeywords, GhSearchHistoryQuery::Commit3,
        ] $row => $body, else => $other)
    };
}

/// Binds `$row` to the query struct of an operation that names its
/// repository (all but pull requests, where it is optional); `$other`
/// answers for pull requests.
macro_rules! repo_query {
    ($query:expr, $row:ident => $body:expr, else => $other:expr) => {
        variant_field!($query, each [
            GhSearchHistoryQuery::Issue, GhSearchHistoryQuery::CommitKeywords,
            GhSearchHistoryQuery::Commit3, GhSearchHistoryQuery::WorkflowRun,
            GhSearchHistoryQuery::CodeScanningAlert, GhSearchHistoryQuery::DependabotAlert,
            GhSearchHistoryQuery::Diff,
        ] $row => $body, else => $other)
    };
}

fn pull_request(query: &GhSearchHistoryQuery) -> Option<&GhSearchHistoryQueryPullRequest> {
    variant_field!(query, each [GhSearchHistoryQuery::PullRequest] row => Some(row), else => None)
}
pub(crate) fn operation(query: &GhSearchHistoryQuery) -> HistoryOperation {
    match query {
        GhSearchHistoryQuery::PullRequest(_) => HistoryOperation::PullRequest,
        GhSearchHistoryQuery::Issue(_) => HistoryOperation::Issue,
        GhSearchHistoryQuery::CommitKeywords(_) | GhSearchHistoryQuery::Commit3(_) => {
            HistoryOperation::Commit
        }
        GhSearchHistoryQuery::WorkflowRun(_) => HistoryOperation::WorkflowRun,
        GhSearchHistoryQuery::CodeScanningAlert(_) | GhSearchHistoryQuery::DependabotAlert(_) => {
            HistoryOperation::Alert
        }
        GhSearchHistoryQuery::Diff(_) => HistoryOperation::Diff,
    }
}
pub(crate) fn owner(query: &GhSearchHistoryQuery) -> Option<&str> {
    repo_query!(query, row => Some(row.owner.as_str()),
        else => pull_request(query)?.owner.as_deref().map(String::as_str))
}
pub(crate) fn repo(query: &GhSearchHistoryQuery) -> Option<&str> {
    repo_query!(query, row => Some(row.repo.as_str()),
        else => pull_request(query)?.repo.as_deref().map(String::as_str))
}
pub(crate) fn keywords(query: &GhSearchHistoryQuery) -> Vec<&str> {
    variant_field!(query, each [
        GhSearchHistoryQuery::PullRequest, GhSearchHistoryQuery::Issue,
        GhSearchHistoryQuery::CommitKeywords,
    ] row => row.keywords.iter().map(|value| value.as_str()).collect(), else => Vec::new())
}
pub(crate) fn fields(query: &GhSearchHistoryQuery) -> Vec<String> {
    each_query!(query, row => row.fields.iter().map(ToString::to_string).collect(), else => Vec::new())
}
/// The page a numbered listing reads; `None` for one paged by a cursor
/// (Dependabot alerts, a diff walk).
pub(crate) fn page(query: &GhSearchHistoryQuery) -> Option<usize> {
    variant_field!(query, each [
        GhSearchHistoryQuery::PullRequest, GhSearchHistoryQuery::Issue,
        GhSearchHistoryQuery::CommitKeywords, GhSearchHistoryQuery::Commit3,
        GhSearchHistoryQuery::WorkflowRun, GhSearchHistoryQuery::CodeScanningAlert,
    ] row => Some(saturating_usize(row.page.get())), else => None)
}
/// Rows per page: the query's `limit`, its contract default when omitted.
pub(crate) fn limit(query: &GhSearchHistoryQuery) -> usize {
    variant_field!(query, each [
        GhSearchHistoryQuery::PullRequest, GhSearchHistoryQuery::Issue,
        GhSearchHistoryQuery::CommitKeywords, GhSearchHistoryQuery::Commit3,
        GhSearchHistoryQuery::WorkflowRun, GhSearchHistoryQuery::CodeScanningAlert,
        GhSearchHistoryQuery::DependabotAlert, GhSearchHistoryQuery::Diff,
    ] row => saturating_usize(row.limit.get()))
}
pub(crate) fn path(query: &GhSearchHistoryQuery) -> Option<&str> {
    variant_field!(query, each [GhSearchHistoryQuery::Commit3]
        row => row.path.as_deref().map(String::as_str), else => None)
}
pub(crate) fn reference(query: &GhSearchHistoryQuery) -> Option<&str> {
    variant_field!(query, each [GhSearchHistoryQuery::Commit3]
        row => row.ref_.as_deref().map(String::as_str), else => None)
}
pub(crate) fn committed_at(query: &GhSearchHistoryQuery) -> Option<&DateRange> {
    variant_field!(query, each [GhSearchHistoryQuery::Commit3]
        row => row.filters.as_ref()?.committed_at.as_ref(), else => None)
}
fn sort_value(query: &GhSearchHistoryQuery) -> Option<&octocode_contract_types::HistorySearchSort> {
    variant_field!(query, each [GhSearchHistoryQuery::PullRequest, GhSearchHistoryQuery::Issue]
        row => row.sort.as_ref(), else => None)
}
pub(crate) fn sort(query: &GhSearchHistoryQuery) -> Option<String> {
    use octocode_contract_types::{HistorySearchSort, HistorySearchSortDescendingBy, SearchSortBy};
    let key = match sort_value(query)? {
        HistorySearchSort::DescOnly(sort) => match sort.by {
            SearchSortBy::Relevance => "best-match",
            SearchSortBy::CommentsCount => "comments",
            SearchSortBy::ReactionCount => "reactions",
        },
        HistorySearchSort::Descending(sort) => match sort.by {
            HistorySearchSortDescendingBy::CreatedAt => "created",
            HistorySearchSortDescendingBy::UpdatedAt => "updated",
        },
    };
    Some(key.to_owned())
}
pub(crate) fn order(query: &GhSearchHistoryQuery) -> Option<String> {
    use octocode_contract_types::HistorySearchSort;
    Some(match sort_value(query)? {
        HistorySearchSort::DescOnly(sort) => sort.order.to_string(),
        HistorySearchSort::Descending(sort) => sort.order.to_string(),
    })
}
