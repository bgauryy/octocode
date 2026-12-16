//! Routing (search or REST list) and the GitHub search terms a query runs.
use super::{GhSearchHistoryQuery, HistoryOperation, HistorySearch};
use crate::gh_search_history::gh_search_history_query;
use crate::gh_shared::keywords::{self, Dash, Refusal};
use crate::gh_shared::query::SearchTerms;
use octocode_github::{
    Deployment, ProviderError, ProviderErrorKind, qualifier_value, validate_person_name,
};
use octocode_runtime_base::id::ToolId;

/// A keyword-less issue or pull-request search runs newest created first,
/// the sort's documented default without keywords (and the REST list
/// order), instead of search's unordered best-match.
fn lists_newest_first(q: &GhSearchHistoryQuery) -> bool {
    matches!(
        gh_search_history_query::operation(q),
        HistoryOperation::Issue | HistoryOperation::PullRequest
    ) && gh_search_history_query::keywords(q).is_empty()
        && gh_search_history_query::sort(q).is_none_or(|sort| sort == "best-match")
}

/// The order GitHub search runs a query in, as `(sort, order)`; no sort is
/// best match. Commit search runs newest first by committer date, and a
/// keyword-less issue or pull-request search newest first by creation.
pub(super) fn search_order(q: &GhSearchHistoryQuery) -> (Option<String>, Option<String>) {
    if gh_search_history_query::operation(q) == HistoryOperation::Commit {
        return (Some("committer-date".into()), Some("desc".into()));
    }
    if lists_newest_first(q) {
        return (Some("created".into()), Some("desc".into()));
    }
    (
        gh_search_history_query::sort(q).filter(|sort| sort != "best-match"),
        gh_search_history_query::order(q),
    )
}

/// Issue-style qualifiers only the search API understands.
pub(super) fn needs_issue_search_qualifiers(q: &HistorySearch) -> bool {
    let f = q.filters();
    !gh_search_history_query::keywords(q).is_empty()
        || q.author().is_some()
        || f.assignee.is_some()
        || !q.label().is_empty()
        || f.mentions.is_some()
        || f.commenter.is_some()
        || f.reactions.is_some()
        || f.linked.is_some()
        || f.comments.is_some()
        || f.created.is_some()
        || f.updated.is_some()
        || f.closed.is_some()
        || !f.match_kinds.is_empty()
        || matches!(
            gh_search_history_query::sort(q).as_deref(),
            Some("comments" | "reactions")
        )
}

pub(super) fn should_use_search_for_prs(q: &HistorySearch) -> bool {
    let f = q.filters();
    // The REST list endpoint needs owner+repo; anything broader is search.
    gh_search_history_query::owner(q).is_none()
        || gh_search_history_query::repo(q).is_none()
        || needs_issue_search_qualifiers(q)
        || f.unmerged.is_some()
        || f.reviewed_by.is_some()
        || q.head().is_some()
        || q.base().is_some()
        || f.merged.is_some()
        || q.state().as_deref() == Some("merged")
}

/// Whether the operation runs the search API (else a REST list endpoint).
/// Issues always use search: GitHub's REST /issues list interleaves pull
/// requests, so filtering them out of provider pages underfills pages and
/// makes page numbers skip. `is:issue` search pages count issues only.
pub(super) fn uses_search(q: &HistorySearch) -> bool {
    match gh_search_history_query::operation(q) {
        HistoryOperation::Commit => !gh_search_history_query::keywords(q).is_empty(),
        HistoryOperation::Issue => true,
        HistoryOperation::PullRequest => should_use_search_for_prs(q),
        // Served by their own modules before any search is built.
        HistoryOperation::WorkflowRun | HistoryOperation::Alert | HistoryOperation::Diff => false,
    }
}

pub(super) fn required_repo(q: &GhSearchHistoryQuery) -> Result<(&str, &str), ProviderError> {
    gh_search_history_query::owner(q)
        .zip(gh_search_history_query::repo(q))
        .ok_or_else(|| {
            ProviderError::new(ProviderErrorKind::Validation, "owner and repo are required")
        })
}

/// Person fields become `author:`-style qualifiers: reject anything that is
/// not a GitHub name before it can rewrite the search scope (the contract
/// validates owner and repo).
pub(super) fn validate_history_scope(q: &HistorySearch) -> Result<(), ProviderError> {
    let f = q.filters();
    for (field, value) in [("author", q.author()), ("committer", q.committer())]
        .into_iter()
        .chain(f.people())
    {
        if let Some(value) = value {
            validate_person_name(field, value)?;
        }
    }
    Ok(())
}

pub(super) fn resolve_commit_window(q: &GhSearchHistoryQuery) -> (Option<String>, Option<String>) {
    match gh_search_history_query::committed_at(q) {
        Some(range) => (
            range.from.as_ref().map(ToString::to_string),
            range.to.as_ref().map(ToString::to_string),
        ),
        None => (None, None),
    }
}

fn commit_terms(q: &HistorySearch, out: &mut SearchTerms) -> Result<(), ProviderError> {
    let f = q.filters();
    let (o, r) = required_repo(q)?;
    out.scope(Some(o), Some(r));
    for (field, value) in [("author", q.author()), ("committer", q.committer())] {
        if let Some(value) = value {
            let key = if value.contains('@') {
                format!("{field}-email")
            } else {
                field.into()
            };
            out.push(format!("{key}:{value}"));
        }
    }
    out.text("committer-date", f.committed.as_deref());
    Ok(())
}

/// One `label:` term. Names joined by a comma (`bug,help wanted`) match
/// either, each quoted by itself: quoted together they are one name no
/// repository has. A comma followed by a space stands in the name.
fn label_term(label: &str, out: &mut SearchTerms) {
    let names: Vec<&str> = label.split(',').collect();
    if names
        .iter()
        .any(|name| name.is_empty() || name.starts_with(char::is_whitespace))
    {
        return out.text("label", Some(label));
    }
    let names: Vec<String> = names.into_iter().map(qualifier_value).collect();
    out.push(format!("label:{}", names.join(",")));
}

fn issue_terms(q: &HistorySearch, out: &mut SearchTerms) -> Result<(), ProviderError> {
    let f = q.filters();
    if let Some(fields) = matched_in(q) {
        out.push(fields);
    }
    let pull_request = matches!(
        gh_search_history_query::operation(q),
        HistoryOperation::PullRequest
    );
    out.push(if pull_request { "is:pr" } else { "is:issue" });
    // Pull-request search is cross-repo capable (contract: owner and repo
    // optional); issue search stays repository-scoped.
    if !pull_request {
        required_repo(q)?;
    }
    out.scope(
        gh_search_history_query::owner(q),
        gh_search_history_query::repo(q),
    );
    out.text("is", q.state().as_deref());
    if f.unmerged == Some(true) {
        out.push("is:unmerged");
    }
    for (k, v) in [("author", q.author())]
        .into_iter()
        .chain(f.people())
        .chain([
            ("head", q.head()),
            ("base", q.base()),
            ("created", f.created.as_deref()),
            ("updated", f.updated.as_deref()),
            ("merged", f.merged.as_deref()),
            ("closed", f.closed.as_deref()),
            ("comments", f.comments.as_deref()),
            ("reactions", f.reactions.as_deref()),
        ])
    {
        out.text(k, v);
    }
    if let Some(linked) = &f.linked {
        out.push(linked.as_str());
    }
    for label in q.label() {
        label_term(label, out);
    }
    Ok(())
}

/// One history search as GitHub is asked it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Search {
    pub(super) terms: String,
    /// Read by GitHub's advanced issue search.
    pub(super) advanced: bool,
}

/// The keywords in the one form that asks what they say: the classic search
/// wherever it can, else the advanced issue search. Commit search has no
/// advanced form, and an Enterprise Server may ignore the parameter and rank
/// where it should filter, so both refuse with the searches that ask the
/// same question. A `-word` is text (`-Zbuild-std`), as [`dash_note`] says.
pub(super) fn keyword_form(q: &HistorySearch, deployment: Deployment) -> Result<Search, Refusal> {
    let read = keywords::parse(&gh_search_history_query::keywords(q), Dash::Text)?;
    if let Some(terms) = read.classic() {
        return Ok(Search {
            terms,
            advanced: false,
        });
    }
    let commits = gh_search_history_query::operation(q) == HistoryOperation::Commit;
    if commits || deployment == Deployment::Server {
        return Err(read.split(ToolId::GhSearchHistory));
    }
    Ok(Search {
        terms: read.advanced(matched_in(q).as_deref()),
        advanced: true,
    })
}

/// The text fields keywords search (`in:title,body`).
fn matched_in(q: &HistorySearch) -> Option<String> {
    let fields = &q.filters().match_kinds;
    (!fields.is_empty()).then(|| format!("in:{}", fields.join(",")))
}

/// What a keyword spelled `-word` beside others asked for: text, which the
/// rows do not show.
pub(super) fn dash_note(q: &HistorySearch) -> Option<String> {
    let keywords = gh_search_history_query::keywords(q);
    let dashed = keywords
        .iter()
        .filter(|_| keywords.len() > 1)
        .find_map(|keyword| keywords::excluded(keyword.trim()).map(|word| (keyword, word)));
    dashed.map(|(keyword, word)| {
        format!("Keyword `{keyword}` matches as text; `NOT {word}` excludes it.")
    })
}

/// The search a query runs.
pub(super) fn build_query(
    q: &HistorySearch,
    deployment: Deployment,
) -> Result<Search, ProviderError> {
    validate_history_scope(q)?;
    let Search { terms, advanced } = keyword_form(q, deployment)
        .map_err(|refusal| ProviderError::new(ProviderErrorKind::Validation, refusal.message))?;
    let mut out = SearchTerms::of(terms);
    match gh_search_history_query::operation(q) {
        HistoryOperation::Commit => commit_terms(q, &mut out)?,
        HistoryOperation::PullRequest | HistoryOperation::Issue => {
            issue_terms(q, &mut out)?;
        }
        HistoryOperation::WorkflowRun | HistoryOperation::Alert | HistoryOperation::Diff => {}
    }
    Ok(Search {
        terms: out.finish(),
        advanced,
    })
}
