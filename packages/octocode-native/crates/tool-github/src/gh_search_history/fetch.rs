//! One provider page: a search, a commit list or a pull-request connection.
use super::{HistoryOperation, HistorySearch, gh_search_history_query, query};
use octocode_github::{
    CommitListRequest, GitHubTransport, HistoryPage, HistoryRequest, ProviderError,
    PullListRequest, RequestContext, RequestSpec,
};
use serde_json::Value;

/// One provider page and the search terms it ran.
pub(super) struct Fetched {
    pub(super) result: HistoryPage,
    pub(super) terms: String,
    /// The commit the path's history ends at, when it renamed the path.
    pub(super) rename: Option<RenameEnd>,
}

/// The commit a path-scoped listing ends at, when that commit gave the path
/// its name: `path` was `previous_path` before it.
pub(super) struct RenameEnd {
    pub(super) commit: String,
    pub(super) previous_path: String,
    /// The commit's first parent: the last state under the previous path.
    pub(super) parent: Option<String>,
}

pub(super) async fn fetch(
    transport: &GitHubTransport,
    query: &HistorySearch,
    page: usize,
    per: usize,
    searching: bool,
    context: &RequestContext,
) -> Result<Fetched, ProviderError> {
    if let super::GhSearchHistoryQuery::PullRequest(row) = &**query
        && row.after.is_some()
        && (searching || projection(&row.fields).is_none())
    {
        return Err(ProviderError::new(
            octocode_github::ProviderErrorKind::Validation,
            "This pull request continuation cannot switch to REST. Restart the listing.",
        ));
    }
    let search = query::build_query(query, transport.endpoint().deployment())?;
    let (sort, order) = query::search_order(query);
    let request = HistoryRequest {
        query: search.terms,
        advanced: search.advanced,
        page,
        per_page: per,
        sort,
        order,
    };
    let result = match gh_search_history_query::operation(query) {
        HistoryOperation::Commit if searching => {
            transport.search_commits(&request, context).await?
        }
        HistoryOperation::Commit => list_commits(transport, query, page, per, context).await?,
        HistoryOperation::PullRequest if !searching => {
            list_pull_requests(transport, query, page, per, context).await?
        }
        HistoryOperation::PullRequest | HistoryOperation::Issue => {
            transport.search_issues(&request, context).await?
        }
        HistoryOperation::WorkflowRun | HistoryOperation::Alert | HistoryOperation::Diff => {
            return Err(ProviderError::new(
                octocode_github::ProviderErrorKind::Validation,
                "runs, alerts and diff searches are not issue searches",
            ));
        }
    };
    let rename = match (
        gh_search_history_query::operation(query),
        gh_search_history_query::path(query),
    ) {
        (HistoryOperation::Commit, Some(path)) if !searching && !result.has_more => {
            rename_end(transport, query, path, &result.items, context).await
        }
        _ => None,
    };
    Ok(Fetched {
        result,
        terms: request.query,
        rename,
    })
}

/// A path's history ends where the path began: when its oldest listed commit
/// renamed it, the commit's own file list says from what. One read of that
/// commit; a read that fails or finds no rename says nothing.
async fn rename_end(
    transport: &GitHubTransport,
    query: &HistorySearch,
    path: &str,
    items: &[Value],
    context: &RequestContext,
) -> Option<RenameEnd> {
    let commit = items.last()?.get("sha")?.as_str()?;
    let (owner, repo) = query::required_repo(query).ok()?;
    let url = transport
        .endpoint()
        .rest(&["repos", owner, repo, "commits", commit])
        .ok()?;
    let page = transport
        .execute(RequestSpec::get(url), context)
        .await
        .ok()?;
    decode_rename(&page.body, commit, path)
}

/// The commit can contain megabytes of patches. Let serde skip them instead
/// of allocating every patch, message and nested author to find a rename.
fn decode_rename(body: &[u8], commit: &str, path: &str) -> Option<RenameEnd> {
    #[derive(serde::Deserialize)]
    struct Commit {
        files: Vec<Object<File>>,
        #[serde(default)]
        parents: Value,
    }

    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        filename: Value,
        #[serde(default)]
        status: Value,
        #[serde(default)]
        previous_filename: Value,
    }

    // A derived struct also accepts positional arrays. Only JSON objects
    // represent files or commits on this endpoint.
    struct Object<T>(T);
    impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Object<T> {
        fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
            struct Visitor<T>(std::marker::PhantomData<T>);
            impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
                type Value = Object<T>;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("an object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    map: A,
                ) -> Result<Self::Value, A::Error> {
                    T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
                }
            }
            decoder.deserialize_map(Visitor(std::marker::PhantomData))
        }
    }
    let Object(Commit { files, parents }) = match serde_json::from_slice(body) {
        Ok(read) => read,
        // Preserve a later valid row if a nonstandard provider mixes in
        // invalid entries. The fallback also keeps last-key-wins parsing.
        Err(error) if error.is_data() => {
            let mut read: Value = serde_json::from_slice(body).ok()?;
            read.get_mut("files")?
                .as_array_mut()?
                .retain(Value::is_object);
            serde_json::from_value(read).ok()?
        }
        Err(_) => return None,
    };
    let Object(file) = files.into_iter().find(|Object(file)| {
        file.filename == path
            && matches!(file.status.as_str(), Some("renamed" | "added"))
            && file.previous_filename.is_string()
    })?;
    let previous_path = file.previous_filename;
    let Value::String(previous_path) = previous_path else {
        return None;
    };
    Some(RenameEnd {
        commit: commit.to_owned(),
        previous_path,
        parent: parents[0]["sha"].as_str().map(str::to_owned),
    })
}

async fn list_commits(
    transport: &GitHubTransport,
    query: &HistorySearch,
    page: usize,
    per: usize,
    context: &RequestContext,
) -> Result<HistoryPage, ProviderError> {
    let (o, r) = query::required_repo(query)?;
    let (since, until) = query::resolve_commit_window(query);
    transport
        .list_commits_by_committer(
            &CommitListRequest {
                owner: o.into(),
                repo: r.into(),
                branch: gh_search_history_query::reference(query).map(str::to_owned),
                path: gh_search_history_query::path(query).map(str::to_owned),
                author: query.author().map(str::to_owned),
                since,
                until,
                page,
                per_page: per,
            },
            query.committer(),
            context,
        )
        .await
}

async fn list_pull_requests(
    transport: &GitHubTransport,
    query: &HistorySearch,
    page: usize,
    per: usize,
    context: &RequestContext,
) -> Result<HistoryPage, ProviderError> {
    let (o, r) = query::required_repo(query)?;
    let request = PullListRequest {
        owner: o.into(),
        repo: r.into(),
        state: query.state(),
        head: query.head().map(str::to_owned),
        base: query.base().map(str::to_owned),
        sort: gh_search_history_query::sort(query),
        order: gh_search_history_query::order(query),
        page,
        per_page: per,
    };
    if let super::GhSearchHistoryQuery::PullRequest(row) = &**query
        && let Some(projection) = projection(&row.fields)
        && let Some(result) = transport
            .projected_pulls(
                &request,
                projection,
                row.after.as_deref().map(String::as_str),
                context,
            )
            .await?
    {
        return Ok(result);
    }
    transport.list_pull_requests(&request, context).await
}

fn projection(
    fields: &[octocode_contract_types::GhSearchHistoryQueryPullRequestFieldsItem],
) -> Option<octocode_github::PullProjection> {
    use octocode_contract_types::GhSearchHistoryQueryPullRequestFieldsItem as Field;
    use octocode_github::PullProjection;
    // Body is already present for cross-field redaction. The list route
    // handles state and ordering; search-only qualifiers never arrive here.
    if fields.is_empty() {
        return Some(PullProjection::SUMMARY);
    }
    let mut selected = PullProjection::default();
    for field in fields {
        match field {
            Field::Number | Field::Title | Field::Repo | Field::Owner | Field::Body => {}
            Field::State | Field::MergedAt => selected.lifecycle = true,
            Field::CreatedAt => selected.created = true,
            Field::UpdatedAt => selected.updated = true,
            Field::Author => selected.author = true,
            Field::BaseRef => selected.base = true,
            Field::Labels
            | Field::CommentsCount
            | Field::ReactionCount
            | Field::TotalCommentsCount
            | Field::MergeCommitSha => return None,
        }
    }
    Some(selected)
}

#[cfg(test)]
mod tests;
