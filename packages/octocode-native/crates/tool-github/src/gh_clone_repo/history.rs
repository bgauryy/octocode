//! The history a diff search walks: a repository's shared clone store (every
//! commit and tree, no blob) holding the pinned commit, pinned, made and
//! fetched exactly as a ghCloneRepo row's is, with no checkout.
use super::git::history;
use super::plan::prepare_clone;
use super::validate::validate_query;
use super::{CloneFailure, GitError, check_control, pin::pin, storage};
use crate::gh_git::endpoint::{repository_url, web_root};
use crate::gh_git::{GitSetup, PinnedHistory, StoreGuard};
use octocode_contract_types::{ErrorCode, GhCloneRepoQuery};
use octocode_github::{GitHubProvider, RequestContext};
use std::path::PathBuf;
use std::sync::Arc;

/// The store of `owner/repo` holding the commit `reference` (else the
/// default branch) names, resolved with the caller's credential on every
/// call. Needs persistent storage, as a clone does.
pub async fn history_store(
    provider: &GitHubProvider,
    (owner, repo): (&str, &str),
    reference: Option<&str>,
    request: &RequestContext,
    setup: &Arc<GitSetup>,
) -> Result<PinnedHistory, CloneFailure> {
    super::require_persistent_storage(setup.config.persistent)?;
    let decode = |error: octocode_contract_types::error::ConversionError| {
        CloneFailure::Clone(GitError::new(ErrorCode::InvalidInput, error.to_string()))
    };
    let query = GhCloneRepoQuery {
        owner: owner.parse().map_err(decode)?,
        repo: repo.parse().map_err(decode)?,
        ref_: reference.map(str::parse).transpose().map_err(decode)?,
        paths: Vec::new(),
    };
    validate_query(&query).map_err(CloneFailure::Clone)?;
    let (pin, prepared) = futures_util::future::join(
        pin(provider, &query, request),
        setup.off_runtime(prepare_clone),
    )
    .await;
    let pin = pin?;
    prepared.map_err(CloneFailure::from)?;
    let (owner, repo, commit) = (pin.owner.clone(), pin.repo.clone(), pin.commit.clone());
    let store = setup
        .off_runtime(move |context| fetch_history(context, &owner, &repo, &commit))
        .await
        .map_err(CloneFailure::from)?;
    let (lock_owner, lock_repo) = (pin.owner.clone(), pin.repo.clone());
    Ok(PinnedHistory {
        store,
        commit: pin.commit,
        label: pin.label,
        owner: pin.owner,
        repo: pin.repo,
        renamed: pin.renamed,
        lock: Arc::new(move |context| store_lock(context, &lock_owner, &lock_repo)),
    })
}

/// Under the store's lock: the newest store generation, holding `commit`;
/// a store git reports damaged, or one an interrupted first fetch left
/// unverified, gives way to a fresh generation, as a clone's does.
fn fetch_history(
    context: &crate::gh_git::GitContext<'_>,
    owner: &str,
    repo: &str,
    commit: &str,
) -> Result<PathBuf, GitError> {
    check_control(context)?;
    let root = web_root(context.endpoint)?;
    let url = repository_url(&root, owner, repo)?;
    let key = storage::StoreKey::new(&context.config.home, owner, repo, root.as_str());
    let _lock = storage::CloneLock::acquire(&key.anchor(), context)?;
    let store = key.current();
    let usable = match history(context, &url, &store, commit) {
        Err(error)
            if error.code == ErrorCode::GitFailed
                && !super::git::store_intact(context, &store)? =>
        {
            false
        }
        other => other?,
    };
    if usable {
        return Ok(store);
    }
    let fresh = key.next_dir();
    if history(context, &url, &fresh, commit)? {
        Ok(fresh)
    } else {
        Err(GitError::new(
            ErrorCode::GitFailed,
            "A fresh clone store has no verified history; nothing was searched.",
        ))
    }
}

/// The lock of the store of `owner/repo`, which a clone that retires a
/// generation also takes.
fn store_lock(
    context: &crate::gh_git::GitContext<'_>,
    owner: &str,
    repo: &str,
) -> Result<StoreGuard, GitError> {
    let root = web_root(context.endpoint)?;
    let key = storage::StoreKey::new(&context.config.home, owner, repo, root.as_str());
    Ok(Box::new(storage::CloneLock::acquire(
        &key.anchor(),
        context,
    )?))
}
