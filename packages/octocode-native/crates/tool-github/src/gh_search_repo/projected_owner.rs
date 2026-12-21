//! Read the public push-ordered listing and its count in one query. A
//! viewer or organization may have non-public rows. Only project those
//! owners when GitHub confirms all their visible repositories are public.
//! Other user listings are public even for a collaborator's credential.
use super::{
    GhSearchRepoQuery, KeptRepositories, Read, access, owner_listing::OwnerListing, walk::Enough,
};
use octocode_github::{
    GitHubProvider, ProviderError, ProviderErrorKind, RepositorySearchItem, RequestContext,
};
use serde_json::{Value, json};

const DOCUMENT: &str = "query($login:String!,$first:Int!,$after:String,$order:RepositoryOrder!,$archived:Boolean){\
 viewer{login} repositoryOwner(login:$login){__typename login \
 any:repositories(ownerAffiliations:OWNER){totalCount} \
 kept:repositories(ownerAffiliations:OWNER,privacy:PUBLIC,isArchived:$archived){totalCount} \
 public:repositories(ownerAffiliations:OWNER,privacy:PUBLIC,first:$first,after:$after,orderBy:$order){\
 totalCount pageInfo{hasNextPage endCursor} \
 nodes{name archived:isArchived fork:isFork pushed_at:pushedAt description stargazers_count:stargazerCount}}}}";

struct Batch {
    rows: Vec<RepositorySearchItem>,
    total: usize,
    next: Option<String>,
}

fn count(value: &Value) -> Option<usize> {
    usize::try_from(value["totalCount"].as_u64()?).ok()
}

fn decode(
    mut data: Value,
    owner: &str,
    start: usize,
    per: usize,
    archive: KeptRepositories,
) -> Option<Batch> {
    let viewer = data["viewer"]["login"]
        .as_str()
        .filter(|login| !login.is_empty())?
        .eq_ignore_ascii_case(owner);
    let found = &mut data["repositoryOwner"];
    let login = found["login"].as_str()?.to_owned();
    if !login.eq_ignore_ascii_case(owner) {
        return None;
    }
    let all = count(&found["public"])?;
    match found["__typename"].as_str()? {
        "User" if !viewer => {}
        "User" | "Organization" if count(&found["any"])? == all => {}
        _ => return None,
    }
    let total = count(&found["kept"])?;
    if total > all || (archive == KeptRepositories::Include && total != all) {
        return None;
    }
    let page = &mut found["public"];
    let remaining = all.checked_sub(start)?;
    let more = page["pageInfo"]["hasNextPage"].as_bool()?;
    let Value::Array(nodes) = page["nodes"].take() else {
        return None;
    };
    if nodes.len() != remaining.min(per) || more != (remaining > per) {
        return None;
    }
    let next = if more {
        Some(
            page["pageInfo"]["endCursor"]
                .as_str()
                .filter(|s| !s.is_empty())?
                .to_owned(),
        )
    } else {
        None
    };
    let mut rows = Vec::with_capacity(nodes.len());
    let mut matches = 0;
    for mut node in nodes {
        let name = node["name"].as_str()?;
        if name.is_empty() || name.contains('/') {
            return None;
        }
        for key in [
            "archived",
            "fork",
            "pushed_at",
            "description",
            "stargazers_count",
        ] {
            node.get(key)?;
        }
        let full_name = format!("{login}/{name}");
        node["full_name"] = Value::String(full_name);
        node["visibility"] = json!("public");
        // These REST-only members are unused by the supported row shapes.
        node["html_url"] = json!("");
        node["default_branch"] = json!("");
        let item = serde_json::from_value(node).ok()?;
        if super::owner_listing::kept(archive, &item)? {
            matches += 1;
        }
        rows.push(item);
    }
    // Counts from a partial or contradictory response are not evidence.
    if matches > total || rows.len() - matches > all - total {
        return None;
    }
    Some(Batch { rows, total, next })
}

pub(super) async fn read(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    owner: &str,
    (offset, per): (usize, usize),
    context: &RequestContext,
    enough: &mut (dyn Enough + Send),
) -> Result<Option<Read>, ProviderError> {
    if provider.transport.endpoint().credential_host() != "github.com"
        || context.resolved_credential().is_none()
        || access::fields(query).iter().any(|f| {
            !matches!(
                f.as_str(),
                "owner"
                    | "repo"
                    | "stars"
                    | "archived"
                    | "fork"
                    | "visibility"
                    | "pushedAt"
                    | "description"
            )
        })
    {
        return Ok(None);
    }
    connection(provider, query, owner, (offset, per), context, enough).await
}

async fn connection(
    provider: &GitHubProvider,
    query: &GhSearchRepoQuery,
    owner: &str,
    (offset, per): (usize, usize),
    context: &RequestContext,
    enough: &mut (dyn Enough + Send),
) -> Result<Option<Read>, ProviderError> {
    let archive = access::archive(query);
    let archived = match archive {
        KeptRepositories::Only => Some(true),
        KeptRepositories::Exclude => Some(false),
        KeptRepositories::Include => None,
    };
    let order = access::order(query);
    let walk = format!("{owner}:{order}:{archived:?}:{per}");
    let initial = offset == 0;
    if initial && !provider.transport.graphql_available(context)
        || !initial && context.owner_position(&walk, 0).is_none()
    {
        return Ok(None);
    }
    // The first request respects the caller's limit. Later provider pages
    // can read up to 100 compact rows, even when filtering most of them.
    let max = octocode_github::MAX_PER_PAGE;
    let mut start = if offset < per {
        0
    } else {
        offset - (offset - per) % max
    };
    let invalid = || {
        ProviderError::new(
            ProviderErrorKind::Decode,
            "GitHub returned an inconsistent repository listing. Restart the listing.",
        )
    };
    let mut after = if start == 0 {
        None
    } else {
        Some(context.owner_position(&walk, start).ok_or_else(invalid)?)
    };
    let mut listing = OwnerListing::default();
    let mut total = None;
    loop {
        let first = if start == 0 { per } else { max };
        let variables = json!({"login":owner, "first":first, "after":after, "archived":archived,
            "order":{"field":"PUSHED_AT","direction":order.to_ascii_uppercase()}});
        let fallback = initial && start == 0;
        let page = match provider
            .transport
            .execute_search_graphql(DOCUMENT, variables, context)
            .await
        {
            Ok(page) => page,
            Err(error)
                if fallback
                    && (error.is_graphql_timeout()
                        || matches!(
                            error.kind,
                            ProviderErrorKind::NotFound
                                | ProviderErrorKind::Decode
                                | ProviderErrorKind::Permission
                                | ProviderErrorKind::Validation
                                | ProviderErrorKind::ResponseTooLarge
                        )) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let batch = page
            .data
            .filter(|_| page.errors.is_empty())
            .and_then(|data| decode(data, owner, start, first, archive));
        let Some(batch) = batch else {
            return if fallback { Ok(None) } else { Err(invalid()) };
        };
        if fallback {
            context.record_owner_position(&walk, 0, String::new());
            total = Some(batch.total);
        }
        listing.append(
            batch.rows,
            start,
            offset.saturating_sub(start),
            archive,
            batch.next.is_some(),
        )?;
        if let Some(cursor) = batch.next {
            if after.as_ref() == Some(&cursor) {
                return Err(invalid());
            }
            start = listing.read_to;
            context.record_owner_position(&walk, start, cursor.clone());
            after = Some(cursor);
        }
        if !listing.more || enough.holds(&listing.kept) {
            return Ok(Some(Read::Listing { listing, total }));
        }
    }
}

#[cfg(test)]
mod tests;
