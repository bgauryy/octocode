//! Counts GitHub's GraphQL API states without listing rows: the matches of
//! several searches, and the repositories an owner listing walks. They spend
//! GraphQL points, never one of the repository searches a minute allows. A
//! count is evidence beside the page, never a page: a failed or refused read
//! states none.
use octocode_contract_types::KeptRepositories;
use octocode_github::{GitHubProvider, ProviderError, RequestContext};
use serde_json::{Value, json};

/// The match count of each repository search in `terms` (GitHub search
/// strings), from one GraphQL request; `None` for each when the request
/// fails or names no count. A cancelled or timed-out request is the call's
/// own failure.
pub(super) async fn search_counts(
    provider: &GitHubProvider,
    terms: Vec<String>,
    context: &RequestContext,
) -> Result<Vec<Option<usize>>, ProviderError> {
    let none = || vec![None; terms.len()];
    if terms.is_empty() || !provider.transport.graphql_available(context) {
        return Ok(none());
    }
    let params = (0..terms.len())
        .map(|at| format!("$q{at}: String!"))
        .collect::<Vec<_>>()
        .join(", ");
    let fields = (0..terms.len())
        .map(|at| {
            format!(
                "p{at}: search(type: REPOSITORY, first: 0, query: $q{at}) {{ repositoryCount }}"
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    let variables = terms
        .iter()
        .enumerate()
        .map(|(at, term)| (format!("q{at}"), json!(term)))
        .collect::<serde_json::Map<_, _>>();
    let document = format!("query({params}) {{ {fields} }}");
    // Counts are search answers: a repeat of the same counts inside the
    // search window is answered by the kept one, disclosed as reused.
    let page = match provider
        .transport
        .execute_search_graphql(&document, Value::Object(variables), context)
        .await
    {
        Ok(page) => page,
        Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
        Err(_) => return Ok(none()),
    };
    // An errored count must not suppress a wider search as a known zero.
    // Retain independent aliases only when we can attribute every error.
    let mut data = page.data.unwrap_or(Value::Null);
    for error in page.errors {
        let Some(alias) = error.path.first().and_then(Value::as_str) else {
            return Ok(none());
        };
        let Some(at) = alias
            .strip_prefix('p')
            .and_then(|n| n.parse::<usize>().ok())
        else {
            return Ok(none());
        };
        if at >= terms.len() || alias != format!("p{at}") {
            return Ok(none());
        }
        if let Some(count) = data.get_mut(alias) {
            *count = Value::Null;
        }
    }
    Ok((0..terms.len())
        .map(|at| {
            data[format!("p{at}")]["repositoryCount"]
                .as_u64()
                .map(octocode_engine::num::saturating_usize)
        })
        .collect())
}

/// How many repositories `owner`'s listing walks under `archive`: the
/// repositories it owns (no collaborator's), all an organization's and the
/// token user's own that the token can see, another user's public ones, as
/// the REST listing reads them. `None` when GraphQL is unavailable or the
/// login is no owner.
pub(super) async fn owner_repositories(
    provider: &GitHubProvider,
    owner: &str,
    archive: KeptRepositories,
    context: &RequestContext,
) -> Result<Option<usize>, ProviderError> {
    if !provider.transport.graphql_available(context) {
        return Ok(None);
    }
    let archived = match archive {
        KeptRepositories::Exclude => ", isArchived: false",
        KeptRepositories::Only => ", isArchived: true",
        KeptRepositories::Include => "",
    };
    let document = format!(
        "query($login: String!) {{ viewer {{ login }} repositoryOwner(login: $login) {{ __typename \
         any: repositories(ownerAffiliations: OWNER{archived}) {{ totalCount }} \
         public: repositories(privacy: PUBLIC, ownerAffiliations: OWNER{archived}) {{ totalCount }} }} }}"
    );
    // The total is the listing's count, kept and reused as a search's counts
    // are for the search window, disclosed by when it was observed.
    let page = match provider
        .transport
        .execute_search_graphql(&document, json!({ "login": owner }), context)
        .await
    {
        Ok(page) => page,
        Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
        Err(_) => return Ok(None),
    };
    let data = page.data.unwrap_or(Value::Null);
    let found = &data["repositoryOwner"];
    // A missing viewer cannot establish that a user's public count
    // covers the listing. The REST rows remain usable without a total.
    let key = match found["__typename"].as_str() {
        Some("Organization") => "any",
        Some("User") => match data["viewer"]["login"].as_str() {
            Some(viewer) if viewer.eq_ignore_ascii_case(owner) => "any",
            Some(viewer) if !viewer.is_empty() => "public",
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    if !page.errors.is_empty() {
        return Ok(None);
    }
    Ok(found[key]["totalCount"]
        .as_u64()
        .map(octocode_engine::num::saturating_usize))
}
