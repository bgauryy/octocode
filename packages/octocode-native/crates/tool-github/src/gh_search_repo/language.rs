//! Evidence about a `language` filter, without mistaking an alias for an ignored qualifier.
use super::{GhSearchRepoQuery, counts, query};
use octocode_github::{GitHubProvider, RequestContext};
use serde_json::Value;

/// GitHub drops a `language:` qualifier it does not know and returns
/// unfiltered rows, while an alias (`golang`) filters to rows that name the
/// language's own word. When no row names `wanted`, the two are told apart by
/// the search's match count with and without the qualifier: equal counts
/// disclose that the filter may have done nothing. The counts are advisory:
/// they spend none of the repository searches a minute allows, so they never
/// wait for that quota, and none back is no evidence.
pub(super) async fn ignored_language(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    rows: &[Value],
    context: &RequestContext,
) -> Option<String> {
    let wanted = super::access::filters(query)?.language.as_deref()?;
    let mut languages = rows
        .iter()
        .filter_map(|row| row["language"].as_str())
        .peekable();
    if languages.peek().is_none() || languages.any(|language| language.eq_ignore_ascii_case(wanted))
    {
        return None;
    }
    let mut without = query.clone();
    if let GhSearchRepoQuery::Search(q) = &mut without
        && let Some(filters) = &mut q.filters
    {
        filters.language = None;
    }
    let terms = [query, &without].map(query::repositories).to_vec();
    let counts = counts::search_counts(provider, terms, context).await.ok()?;
    let [Some(filtered), Some(unfiltered)] = counts.as_slice() else {
        return None;
    };
    // Fact first, then the fix: an alias may still explain it, so the
    // warning says "may".
    (filtered == unfiltered).then(|| format!(
        "filters.language `{wanted}` may be unknown to GitHub: no row has it and the count equals the unfiltered search's; check the language name."
    ))
}
