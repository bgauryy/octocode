//! Failures and their recovery: a renamed repository, the search window, a missing scope or ref.
use super::{HistorySearch, gh_search_history_query, leads};
use crate::gh_shared::GhFailure;
use octocode_github::{ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext};
use serde_json::{Value, json};

/// A history search's failure for `error`, as [`crate::gh_shared::history`] words it.
pub(super) fn history_failure(error: ProviderError) -> GhFailure {
    crate::gh_shared::history::history_tool_failure(error, true)
}

/// [`history_failure`] with its recovery `calls`, and `hints` that label them
/// (empty: the history hint for its error).
fn with_leads(error: ProviderError, calls: Option<Value>, hints: Vec<String>) -> GhFailure {
    let mut failure = history_failure(error);
    if !hints.is_empty() {
        failure.hints = hints;
    }
    failure.calls = calls.map(Box::new);
    failure
}

/// Keywords one search cannot answer as they combine: the refusal, and the
/// searches that ask the same question as its one `repair` batch.
pub(super) fn keyword_failure(
    query: &HistorySearch,
    refusal: crate::gh_shared::keywords::Refusal,
) -> GhFailure {
    let error = ProviderError::new(ProviderErrorKind::Validation, refusal.message);
    let calls = leads::one_search_per_combination(query, refusal.searches)
        .map(|batch| json!({ "repair": batch }));
    with_leads(error, calls, Vec::new())
}

/// Points the query at the repository's canonical name when it was renamed
/// ([`crate::gh_shared::rescope_on_rename`]), returning the rename
/// warnings; `None` when the name stands. A missing repository keeps the
/// original answer, which states it.
pub(super) async fn follow_rename(
    provider: &octocode_github::GitHubProvider,
    query: &mut HistorySearch,
    context: &RequestContext,
) -> Result<Option<Vec<String>>, ProviderError> {
    use crate::gh_shared::Rescope;
    let Some((owner, repo)) =
        gh_search_history_query::owner(query).zip(gh_search_history_query::repo(query))
    else {
        return Ok(None);
    };
    Ok(
        match crate::gh_shared::rescope_on_rename(provider, owner, repo, context).await? {
            Rescope::Renamed {
                owner,
                repo,
                warning,
            } => {
                // A name the contract would reject leaves the query as it is.
                if let Ok(renamed) = crate::gh_shared::with_repo(&query.query, &owner, &repo) {
                    query.query = renamed;
                }
                Some(vec![warning])
            }
            Rescope::Missing(_) | Rescope::Stands(_) => None,
        },
    )
}

/// A page past GitHub's 1,000-result search window, with its one repair:
/// the last reachable page (`repair`).
pub(super) fn window_failure(error: ProviderError, query: &HistorySearch, per: usize) -> GhFailure {
    crate::gh_shared::with_search_repair(
        history_failure(error),
        octocode_runtime_base::id::ToolId::GhSearchHistory,
        &query.query,
        per,
        None,
        None,
    )
}

/// A bare GitHub 404 of a listing, or a search scoped to a missing
/// repository. A commit listing at a `ref` cannot tell a missing ref from a
/// missing repository: the message names the ref and the refs listing is the
/// one lead (it fails on a missing repository). Otherwise the repository
/// itself did not resolve: the message names it and a search for its name is
/// the lead.
pub(super) fn missing_scope_failure(mut error: ProviderError, query: &HistorySearch) -> GhFailure {
    if error.reason == Some(ProviderErrorReason::UserNotFound) {
        let next = leads::without_users(query).map(|lead| json!({ "withoutUsers": lead }));
        return with_leads(error, next, Vec::new());
    }
    // A search scoped to a missing repository fails typed (GitHub's 422);
    // a listing's 404 does not say which of repository and ref is missing.
    let repository_missing = crate::gh_shared::repository_not_found(&error);
    if error.kind != ProviderErrorKind::NotFound || (error.reason.is_some() && !repository_missing)
    {
        return history_failure(error);
    }
    let (Some(owner), Some(repo)) = (
        gh_search_history_query::owner(query),
        gh_search_history_query::repo(query),
    ) else {
        error.message = crate::gh_shared::provider_message(&error).into_boxed_str();
        return history_failure(error);
    };
    let reference = gh_search_history_query::reference(query).filter(|_| !repository_missing);
    let Some(reference) = reference else {
        // The repository itself did not resolve: the message names it, and
        // its recovery is the owner/repo spelling, not a history filter.
        error.message =
            crate::gh_shared::repository_not_found_message(owner, repo).into_boxed_str();
        return with_leads(
            error,
            Some(crate::gh_shared::repository_recovery(Some(owner), repo)),
            vec![crate::gh_shared::REPOSITORY_SEARCH_HINT.to_owned()],
        );
    };
    error.message =
        format!("Ref \"{reference}\" or repository {owner}/{repo} not found").into_boxed_str();
    with_leads(
        error,
        Some(json!({"viewRefs": crate::gh_shared::ref_recovery(owner, repo)})),
        Vec::new(),
    )
}

/// A commit listing at a `ref` that did not resolve ([`missing_scope_failure`]
/// leads with `viewRefs`): when the repository itself resolves, the failure
/// names its default branch and offers the same listing at it.
pub(super) async fn at_default_branch(
    provider: &octocode_github::GitHubProvider,
    mut failure: GhFailure,
    query: &HistorySearch,
    context: &RequestContext,
) -> GhFailure {
    let (Some(owner), Some(repo), Some(reference)) = (
        gh_search_history_query::owner(query),
        gh_search_history_query::repo(query),
        gh_search_history_query::reference(query),
    ) else {
        return failure;
    };
    if !failure
        .calls
        .as_ref()
        .is_some_and(|next| next.get("viewRefs").is_some())
    {
        return failure;
    }
    let row = octocode_runtime_base::response::result::query_row(&query.query, &[]);
    if let Some(retry) = crate::gh_shared::default_branch_retry(
        provider,
        octocode_runtime_base::id::ToolId::GhSearchHistory,
        row,
        &["ref"],
        context,
    )
    .await
    {
        // The repository resolved, so only the ref is missing.
        failure.message =
            retry.message(&format!("Ref \"{reference}\" not found in {owner}/{repo}"));
        let (name, lead) = retry.lead();
        if let Some(next) = failure.calls.as_mut() {
            next[name] = lead;
        }
    }
    failure
}

/// A failure of a search or listing scoped to a repository that did not
/// resolve in this request (typed, or a listing's bare 404 that no answer
/// for the repository explains): when no login is its owner, the failure
/// names the owner and keeps no lead that asks for it
/// ([`crate::gh_shared::failed_read::state_missing_owner`]),
/// as every GitHub read does.
pub(super) async fn at_missing_owner(
    provider: &octocode_github::GitHubProvider,
    mut failure: GhFailure,
    query: &HistorySearch,
    context: &RequestContext,
) -> GhFailure {
    use crate::gh_shared::failed_read::{owner_missing, state_missing_owner};
    let (Some(owner), Some(repo)) = (
        gh_search_history_query::owner(query),
        gh_search_history_query::repo(query),
    ) else {
        return failure;
    };
    let bare = failure.error.kind == ProviderErrorKind::NotFound && failure.error.reason.is_none();
    let unresolved = crate::gh_shared::repository_not_found(&failure.error)
        || (bare
            && !context.repository_resolves(owner, repo)
            && context.read_full_name(owner, repo).is_none());
    if unresolved && owner_missing(provider, owner, context).await {
        state_missing_owner(
            &mut failure.message,
            &mut failure.hints,
            &mut failure.calls,
            owner,
        );
    }
    failure
}
