//! Shared text selection and error reporting for both history tools.
use super::{GhFailure, provider_hint, provider_message, validation_message};
use octocode_contract_types::{CaseMode, LocalFetchQuery, RegexEngine};
use octocode_github::{ProviderError, ProviderErrorKind, ProviderErrorReason};

/// Configure the shared source reader for history text. Keep pattern errors
/// separate from decoding errors: an item reports them on its row, while a
/// diff rejects the search before opening the clone.
pub(crate) fn text_query(
    terms: impl serde::Serialize,
    case_mode: CaseMode,
    engine: RegexEngine,
) -> Result<(LocalFetchQuery, Option<String>), serde_json::Error> {
    let query = serde_json::from_value(serde_json::json!({
        "path":"history.patch", "matchString":terms,
        "caseMode":case_mode, "regexEngine":engine,
    }))?;
    let failure = octocode_tools_shared::source_view::match_spans(&query, "")
        .err()
        .map(|error| format!("Invalid `matchString`: {}", error.detail));
    Ok((query, failure))
}

/// The note of pull-request rows without `totalCommentsCount`: GitHub's
/// whole count (conversation, inline review comments and review bodies,
/// as the output reference defines it) could not be read (GraphQL).
/// `commentsCount` still counts the conversation, as it always does.
pub fn whole_count_unread(context: &octocode_github::RequestContext) -> String {
    comment_counts_unread("totalCommentsCount", context)
}

/// [`whole_count_unread`] of a pull request's `stats`, whose one GraphQL read
/// also counts what bots wrote.
pub fn summary_counts_unread(context: &octocode_github::RequestContext) -> String {
    comment_counts_unread("totalCommentsCount and botEntries", context)
}

fn comment_counts_unread(fields: &str, context: &octocode_github::RequestContext) -> String {
    format!(
        "{fields} unread ({}); commentsCount counts the conversation only.",
        unread_because(context)
    )
}

/// Why a field only GraphQL states was not read. GitHub answers GraphQL to a
/// credential only, so without one it is not asked: a token reads the field.
pub fn unread_because(context: &octocode_github::RequestContext) -> &'static str {
    if context.resolved_credential().is_none() {
        "needs a token"
    } else {
        "GraphQL failed"
    }
}

/// The message and the optional hint for a history failure. `search`
/// distinguishes ghSearchHistory from the direct-fetch ghGetHistoryItem: a
/// search 422 names the query. (The transport types a bogus commit SHA,
/// GitHub's "No commit found", as a missing ref.) Without a hint here the
/// runtime gives the one hint of the error kind, the same for every GitHub
/// tool.
pub fn history_failure(error: &ProviderError, search: bool) -> (String, Option<&'static str>) {
    let message = match error.kind {
        ProviderErrorKind::NotFound
            if matches!(
                error.reason,
                Some(ProviderErrorReason::PullRequestIsIssue | ProviderErrorReason::RefNotFound)
            ) =>
        {
            error.message.to_string()
        }
        // ghGetHistoryItem names the missing item, ref, or repository
        // itself (a bare 404 cannot say which).
        ProviderErrorKind::NotFound if !search || error.reason.is_none() => {
            error.message.to_string()
        }
        ProviderErrorKind::Validation if error.status == Some(422) && search => {
            validation_message(error, "Invalid search query or request parameters")
        }
        ProviderErrorKind::Validation if error.status == Some(422) => {
            validation_message(error, "Invalid request parameters")
        }
        _ => provider_message(error),
    };
    // A search's missing login: GitHub's words name it, and the
    // `withoutUsers` lead is the repair; a hint would only restate them.
    let hint = provider_hint(error)
        .filter(|_| !(search && error.reason == Some(ProviderErrorReason::UserNotFound)));
    (message, hint)
}

/// The failure of a history tool's provider `error`: [`history_failure`]'s
/// message and hint (`search` as there).
pub fn history_tool_failure(error: ProviderError, search: bool) -> GhFailure {
    let (message, hint) = history_failure(&error, search);
    let failure = GhFailure::new(error, message);
    match hint {
        Some(hint) => failure.hint(hint),
        None => failure,
    }
}
