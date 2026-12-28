//! A repository with pull requests or issues turned off: GitHub lists none
//! (a pull request listing answers 404, a search no rows), which is an empty
//! answer for that reason, not a missing repository or an empty filter.
use super::{HistoryOperation, HistorySearch, gh_search_history_query};
use octocode_github::{GitHubTransport, RequestContext};
use serde_json::{Value, json};

/// The empty page of a query whose repository turned its items off
/// (`has_pull_requests` or `has_issues` false in its metadata), read once
/// and only when the listing found nothing; `None` when they are on, the
/// metadata does not say, or the read fails.
pub(super) async fn turned_off(
    transport: &GitHubTransport,
    query: &HistorySearch,
    context: &RequestContext,
) -> Option<Value> {
    let (rows, flag, what) = match gh_search_history_query::operation(query) {
        HistoryOperation::PullRequest => ("pullRequests", "has_pull_requests", "Pull requests"),
        HistoryOperation::Issue => ("issues", "has_issues", "Issues"),
        _ => return None,
    };
    let owner = gh_search_history_query::owner(query)?;
    let repo = gh_search_history_query::repo(query)?;
    let page = transport
        .warm_repository_page(owner, repo, context)
        .await
        .ok()?;
    let metadata: Value = serde_json::from_slice(&page.body).ok()?;
    if metadata.get(flag) != Some(&Value::Bool(false)) {
        return None;
    }
    let name = metadata["full_name"]
        .as_str()
        .map_or_else(|| format!("{owner}/{repo}"), str::to_owned);
    Some(page_of(rows, what, &name))
}

/// The empty page stating why it is empty.
fn page_of(rows: &str, what: &str, name: &str) -> Value {
    let mut data = json!({ rows: [], "status": "empty" });
    octocode_runtime_base::response::paging::push_warnings(
        &mut data,
        [format!(
            "{what} are turned off in {name}: GitHub holds none to list; its changes are its commits (operation commit)."
        )],
    );
    data
}
