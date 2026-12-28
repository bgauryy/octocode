//! GitHub history *search* — pull requests, issues, and commits.
//!
//! The transport reads current REST listings and indexed search pages.
mod alerts;
pub mod diff;
mod disabled;
mod failures;
mod fetch;
mod filters;
mod leads;
pub(crate) mod lines;
mod pull_facts;
mod query;
pub(crate) mod rows;
mod runs;
pub mod selected;
mod shape;
pub use selected::Output;
#[cfg(test)]
mod tests;

use crate::gh_shared::GhFailure;
use failures::{
    at_default_branch, at_missing_owner, follow_rename, history_failure, missing_scope_failure,
    window_failure,
};
use fetch::{Fetched, fetch};
use filters::Filters;
use octocode_contract_types::GhSearchHistoryQuery;
use octocode_github::{
    GitHubTransport, ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext,
};
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::Value;

/// The operation discriminant of a [`GhSearchHistoryQuery`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HistoryOperation {
    PullRequest,
    Issue,
    Commit,
    /// Served by [`runs`]: never searched, never a [`HistorySearch`].
    WorkflowRun,
    /// Served by [`alerts`].
    Alert,
    /// Served by [`diff`], through a history clone.
    Diff,
}

/// Operation-independent views over the generated wire query.
pub(crate) mod gh_search_history_query;

/// A history search with provider predicates derived once from its typed
/// filters. The generated query retains those filters for saved continuations.
#[derive(Clone, Debug)]
pub struct HistorySearch {
    pub query: GhSearchHistoryQuery,
    filters: Filters,
}

impl std::ops::Deref for HistorySearch {
    type Target = GhSearchHistoryQuery;
    fn deref(&self) -> &GhSearchHistoryQuery {
        &self.query
    }
}

impl HistorySearch {
    /// Derives provider predicates from the generated typed filters.
    pub fn new(query: GhSearchHistoryQuery) -> Result<Self, ProviderError> {
        let filters = Filters::of(&query);
        let search = Self { query, filters };
        query::validate_history_scope(&search)?;
        Ok(search)
    }
    fn filters(&self) -> &Filters {
        &self.filters
    }
    pub(crate) fn author(&self) -> Option<&str> {
        self.filters.author.as_deref()
    }
    /// The commit committer filter (`committer:`).
    pub(crate) fn committer(&self) -> Option<&str> {
        self.filters.committer.as_deref()
    }
    /// The PR source branch filter (`head:`).
    pub(crate) fn head(&self) -> Option<&str> {
        self.filters.head.as_deref()
    }
    /// The PR target branch filter (`base:`).
    pub(crate) fn base(&self) -> Option<&str> {
        self.filters.base.as_deref()
    }
    pub(crate) fn state(&self) -> Option<String> {
        self.filters.state.clone()
    }
    /// Labels set by `label:` qualifiers; all must match.
    pub(crate) fn label(&self) -> &[String] {
        &self.filters.label
    }
}

/// Runs one history search: GitHub search for keywords and search-only
/// filters, else the REST list endpoint.
pub async fn execute(
    provider: &octocode_github::GitHubProvider,
    query: GhSearchHistoryQuery,
    context: &RequestContext,
    security: &impl ContentScan,
) -> Result<Value, GhFailure> {
    let transport = &provider.transport;
    // Runs and alerts are REST listings of their own; a diff search needs
    // the git a runtime hands [`diff::run`].
    match &query {
        GhSearchHistoryQuery::WorkflowRun(row) => {
            return runs::run(transport, row, context, security).await;
        }
        GhSearchHistoryQuery::CodeScanningAlert(_) | GhSearchHistoryQuery::DependabotAlert(_) => {
            return alerts::run(transport, &query, context, security).await;
        }
        GhSearchHistoryQuery::Diff(_) => return Err(diff::needs_git()),
        _ => {}
    }
    let mut query = HistorySearch::new(query).map_err(history_failure)?;
    if let Err(refusal) = query::keyword_form(&query, transport.endpoint().deployment()) {
        return Err(failures::keyword_failure(&query, refusal));
    }
    let page = gh_search_history_query::page(&query).unwrap_or(1);
    let per = gh_search_history_query::limit(&query);
    let searching = query::uses_search(&query);
    if searching && let Err(error) = crate::gh_shared::SearchWindow::PageStart.reject(page, per) {
        return Err(window_failure(error, &query, per));
    }
    // A commit search confirms its logins beside the search (one round
    // trip, not two): an unknown login replaces the answer with its typed
    // failure, since the search drops it and answers the unfiltered total.
    let mut unconfirmed = Vec::new();
    let mut fetched =
        if searching && gh_search_history_query::operation(&query) == HistoryOperation::Commit {
            let (confirmed, fetched) = futures_util::future::join(
                confirm_commit_users(transport, &query, context),
                fetch(transport, &query, page, per, searching, context),
            )
            .await;
            unconfirmed = confirmed?;
            fetched
        } else {
            fetch(transport, &query, page, per, searching, context).await
        };
    let mut rename_warnings = Vec::new();
    // GitHub search does not follow renames, so a renamed repository answers
    // with no rows or a 422; only then is the canonical name looked up.
    if searching
        && crate::gh_shared::search_may_be_renamed(&fetched, |fetched| {
            fetched.result.items.is_empty() && fetched.result.total_count == 0
        })
        && let Some(warnings) = follow_rename(provider, &mut query, context)
            .await
            .map_err(history_failure)?
    {
        rename_warnings = warnings;
        fetched = fetch(transport, &query, page, per, searching, context).await;
    }
    let Fetched {
        mut result,
        terms,
        rename,
    } = match fetched {
        Ok(fetched) => fetched,
        Err(error) => {
            // A pull request listing of a repository that turned them off
            // answers 404, as a missing repository does.
            if error.kind == ProviderErrorKind::NotFound
                && let Some(mut empty) = disabled::turned_off(transport, &query, context).await
            {
                octocode_runtime_base::response::result::finish_calls(&mut empty);
                return Ok(empty);
            }
            let failure = missing_scope_failure(error, &query);
            let failure = at_default_branch(provider, failure, &query, context).await;
            return Err(at_missing_owner(provider, failure, &query, context).await);
        }
    };
    // A REST list follows a rename redirect itself: the rows are the
    // renamed repository's, so its leads and pages name the canonical one.
    let redirected = !searching
        && gh_search_history_query::owner(&query)
            .zip(gh_search_history_query::repo(&query))
            .is_some_and(|(owner, repo)| context.followed_rename(owner, repo));
    if redirected
        && let Some(warnings) = follow_rename(provider, &mut query, context)
            .await
            .map_err(history_failure)?
    {
        rename_warnings = warnings;
    }
    // A commit list answers an unknown author with no rows; only an empty
    // list pays for confirming the login.
    if !searching
        && gh_search_history_query::operation(&query) == HistoryOperation::Commit
        && result.items.is_empty()
    {
        unconfirmed = confirm_commit_users(transport, &query, context).await?;
    }
    // A search of a repository that turned its items off finds none.
    if result.items.is_empty()
        && page <= 1
        && let Some(mut empty) = disabled::turned_off(transport, &query, context).await
    {
        for notice in rename_warnings {
            octocode_runtime_base::response::paging::push_notice(&mut empty, notice);
        }
        octocode_runtime_base::response::result::finish_calls(&mut empty);
        return Ok(empty);
    }
    result.warnings.splice(0..0, unconfirmed);
    result.warnings.extend(query::dash_note(&query));
    rows::sanitize_items(&mut result.items, security).map_err(history_failure)?;
    rows::show_bodies(&mut result.items);
    // Rows that state a fact a search item lacks read it: a pull request's
    // whole comment count (the count GitHub's sort and filters use) and its
    // target branch.
    let wanted = pull_facts::Wanted::of(&query, &result.items);
    let unread = pull_facts::read(transport, wanted, &mut result.items, context)
        .await
        .map_err(history_failure)?;
    if let Some(note) = &unread {
        result.warnings.push(note.clone());
    }
    let paging = shape::Paging::new(&result, page, per);
    let mut shaped = shape::shape(&query, result, &paging, terms);
    if unread.is_some() {
        use octocode_runtime_base::response::paging::{PartialReason, mark_partial};
        mark_partial(&mut shaped, PartialReason::ProviderIncompleteResults, &[]);
    }
    if let Some(rename) = &rename {
        leads::disclose_rename(&query, &mut shaped, rename);
    }
    // A rename reads the same on every row and page of the repository: a
    // static notice, said once per response.
    for notice in rename_warnings {
        octocode_runtime_base::response::paging::push_notice(&mut shaped, notice);
    }
    octocode_runtime_base::response::result::finish_calls(&mut shaped);
    Ok(shaped)
}

/// Confirms the logins a commit search or an empty commit list names
/// (`author:`, `committer:`; an email has no profile to look up), each once.
/// GitHub's commit search drops an unknown login and answers the unfiltered
/// total, and the commit list answers it with no rows, where issue and PR
/// search answer a 422; a missing login is that same typed failure. A
/// lookup that fails otherwise never blocks the answer: it is a warning.
async fn confirm_commit_users(
    transport: &GitHubTransport,
    query: &HistorySearch,
    context: &RequestContext,
) -> Result<Vec<String>, GhFailure> {
    let mut logins: Vec<&str> = Vec::new();
    for login in [query.author(), query.committer()].into_iter().flatten() {
        // Apps (`app/name`) have no `/users` route either.
        if !login.contains(['@', '/']) && !logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
            logins.push(login);
        }
    }
    let lookups = logins
        .iter()
        .map(|login| transport.confirm_user(login, context));
    let mut warnings = Vec::new();
    for (login, outcome) in logins
        .iter()
        .zip(futures_util::future::join_all(lookups).await)
    {
        match outcome {
            Ok(()) => {}
            Err(error) if error.reason == Some(ProviderErrorReason::UserNotFound) => {
                return Err(missing_scope_failure(error, query));
            }
            Err(error) if error.kind == ProviderErrorKind::Cancelled => {
                return Err(history_failure(error));
            }
            Err(error) => warnings.push(format!(
                "Could not confirm that user {login} exists ({}); GitHub does not report an unknown login for commits.",
                error.message
            )),
        }
    }
    Ok(warnings)
}
