//! The commit one fresh clone checks out, resolved with the caller's credential.
use super::{CloneFailure, GhCloneRepoQuery, GitError, repository_not_found};
use octocode_contract_types::ErrorCode;
use octocode_github::{
    GitHubProvider, ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext,
};

/// The commit one clone checks out, under the repository's canonical name,
/// and the ref name it was asked for (the default branch's name when none).
pub(super) struct Pin {
    pub(super) owner: String,
    pub(super) repo: String,
    pub(super) commit: String,
    pub(super) label: String,
    /// `owner`/`repo` is the canonical name of a renamed repository.
    pub(super) renamed: bool,
    /// REST stated the repository private: its metadata read, or a page of
    /// it this credential already holds. Nothing more is asked to know it.
    pub(super) private: bool,
}

/// Resolve and authorize the clone's commit with the caller's credential on
/// every call. Any failed answer refuses the row, including rate limits and
/// outages. Redirects supply the canonical repository name without another
/// request when nothing was renamed.
pub(super) async fn pin(
    provider: &GitHubProvider,
    query: &GhCloneRepoQuery,
    request: &RequestContext,
) -> Result<Pin, CloneFailure> {
    let (owner, repo) = (query.owner.as_str(), query.repo.as_str());
    let transport = &provider.transport;
    // Without a ref, the default branch's name and its head commit load
    // together: `HEAD` is that branch's head, so both answers name one commit.
    let (label, commit, private) = match query.ref_.as_deref() {
        Some(reference) => (
            reference.to_owned(),
            transport.commit_sha(owner, repo, reference, request).await,
            transport
                .holds_private_repository(owner, repo, request)
                .await,
        ),
        None => {
            let (metadata, head) = tokio::join!(
                transport.repository_metadata(owner, repo, request),
                transport.commit_sha(owner, repo, "HEAD", request),
            );
            match metadata {
                Ok(metadata) => (metadata.default_branch, head, metadata.private),
                Err(api) => return Err(refused(provider, query, "HEAD", api, request).await),
            }
        }
    };
    let commit = match commit {
        Ok(commit) => commit,
        Err(api) => return Err(refused(provider, query, &label, api, request).await),
    };
    let canonical = crate::gh_shared::canonical_repo(
        provider,
        owner,
        repo,
        request,
        crate::gh_shared::RenameCheck::Redirected,
    )
    .await
    .map_err(CloneFailure::Provider)?;
    let renamed = canonical.is_some();
    let (owner, repo) = canonical.unwrap_or_else(|| (owner.to_owned(), repo.to_owned()));
    Ok(Pin {
        owner,
        repo,
        commit,
        label,
        renamed,
        private,
    })
}

/// The failure of a clone whose commit lookup `api` refused ([`api_refusal`]);
/// a missing ref also names the repository's default branch and offers the
/// same clone at it.
async fn refused(
    provider: &GitHubProvider,
    query: &GhCloneRepoQuery,
    reference: &str,
    api: ProviderError,
    request: &RequestContext,
) -> CloneFailure {
    let missing_ref = api.reason == Some(ProviderErrorReason::RefNotFound);
    let missing_repository = api.kind == ProviderErrorKind::NotFound && !missing_ref;
    let mut failure = api_refusal(query, reference, api).unwrap_or_else(CloneFailure::Provider);
    // A repository that did not resolve names its owner when no such login
    // exists, as every read does.
    if missing_repository
        && let CloneFailure::Clone(error) = &mut failure
        && crate::gh_shared::failed_read::owner_missing(provider, &query.owner, request).await
    {
        crate::gh_shared::failed_read::state_missing_owner(
            &mut error.message,
            &mut error.hints,
            &mut error.calls,
            &query.owner,
        );
    }
    if missing_ref
        && let CloneFailure::Clone(error) = &mut failure
        && let Some(retry) = crate::gh_shared::default_branch_retry(
            provider,
            octocode_runtime_base::id::ToolId::GhCloneRepo,
            octocode_runtime_base::response::result::query_row(query, &[]),
            &["ref"],
            request,
        )
        .await
    {
        error.message = retry.message(&error.message);
        let (name, lead) = retry.lead();
        error
            .calls
            .get_or_insert_with(|| Box::new(serde_json::json!({})))[name] = lead;
    }
    failure
}

/// What a failed `commits/{reference}` answer says about the request: a
/// missing ref or repository is not-found input, a credential the API
/// rejects keeps its provider error. Any other failure (rate limit, outage,
/// timeout) says nothing about the request and is returned unclassified.
pub(super) fn api_refusal(
    query: &GhCloneRepoQuery,
    reference: &str,
    api: ProviderError,
) -> Result<CloneFailure, ProviderError> {
    let status = api.status;
    match (api.kind, api.reason) {
        // The message names the ref and `viewRefs` lists the refs it could
        // name: no hint restates them.
        (_, Some(ProviderErrorReason::RefNotFound)) => Ok(CloneFailure::Clone(
            GitError {
                calls: Some(Box::new(serde_json::json!({
                    "viewRefs": crate::gh_shared::ref_recovery(&query.owner, &query.repo)
                }))),
                ..GitError::new(
                    ErrorCode::NotFound,
                    format!(
                        "Branch, tag, or SHA not found for {}/{}: \"{reference}\"",
                        query.owner, query.repo
                    ),
                )
            }
            .answered(status),
        )),
        (ProviderErrorKind::NotFound, _) => Ok(CloneFailure::Clone(
            repository_not_found(query).answered(status),
        )),
        (ProviderErrorKind::Authentication | ProviderErrorKind::Permission, _) => {
            Ok(CloneFailure::Provider(api))
        }
        _ => Err(api),
    }
}
