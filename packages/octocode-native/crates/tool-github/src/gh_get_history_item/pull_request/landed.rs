//! The commit a merged pull request landed as, where its load may name
//! another one ([`merge_commit`]).
use super::PrPlan;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::util::str_at;
use crate::gh_get_history_item::{HistoryItemRequest, Source, fetch};
use crate::gh_shared::{merge_commit, provider_message};
use octocode_github::{MAX_PER_PAGE, ProviderError, RequestContext};
use serde_json::{Value, json};

/// What the read already knows of the landed commit.
pub(super) enum Known {
    /// GraphQL served the pull request: its projection took the merged event.
    Served,
    /// REST served it; the commit of the merged event, where a GraphQL read
    /// beside it named one.
    Rest(Option<String>),
}

/// Puts the commit the pull request `raw` landed as on its
/// `merge_commit_sha`, or takes the field away and returns why. A pull
/// request REST served, merged before GitHub's field was right, costs the read
/// of its events; every other one costs nothing. A cancelled or timed-out
/// request fails the read.
pub(super) async fn settle(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    plan: &PrPlan,
    raw: &mut Value,
    known: Known,
    context: &RequestContext,
) -> Result<Option<String>, ProviderError> {
    // A later page names no merge commit.
    if gh_get_history_item_query::later_page(query)
        || str_at(raw, "/merged_at").is_none_or(merge_commit::field_holds)
    {
        return Ok(None);
    }
    let event = match known {
        Known::Served => Ok(str_at(raw, "/merge_commit_sha").map(str::to_owned)),
        Known::Rest(Some(commit)) => Ok(Some(commit)),
        Known::Rest(None) => merged_event(source, query, plan, context).await,
    };
    let (commit, unread) = match event {
        Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
        Err(error) => (
            None,
            Some(format!("could not be read ({})", provider_message(&error))),
        ),
        Ok(None) => (None, Some("names no commit".to_owned())),
        Ok(commit) => (commit, None),
    };
    raw["merge_commit_sha"] = json!(commit);
    Ok(unread.map(|why| {
        format!(
            "mergeCommitSha left out: the pull request's merged event {why}, and GitHub's own field can name a test merge on one merged this early."
        )
    }))
}

/// The commit of the pull request's merged event, read from its REST events
/// page by page up to the one that holds it.
async fn merged_event(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    plan: &PrPlan,
    context: &RequestContext,
) -> Result<Option<String>, ProviderError> {
    let path = [
        "repos",
        gh_get_history_item_query::owner(query),
        gh_get_history_item_query::repo(query),
        "issues",
        plan.number.as_str(),
        "events",
    ];
    for page in 1_usize.. {
        let asked = [
            ("per_page", MAX_PER_PAGE.to_string()),
            ("page", page.to_string()),
        ];
        let (events, more) = fetch(source, &path, &asked, context).await?;
        if let Some(event) = merge_commit::in_events(&events) {
            return Ok(str_at(event, "/commit_id")
                .filter(|sha| !sha.is_empty())
                .map(str::to_owned));
        }
        if !more {
            break;
        }
    }
    Ok(None)
}
