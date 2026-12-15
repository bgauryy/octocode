//! The sparse paths of a pinned clone, checked against the commit's trees
//! through the API before git fetches any history: a path the commit lacks
//! fails the row in a few requests instead of after the fetch.
use super::pin::Pin;
use super::{GhCloneRepoQuery, GitError, Sparse};
use crate::gh_shared::{RepoPath, ref_recovery};
use octocode_contract_types::ErrorCode;
use octocode_github::{GitHubProvider, RequestContext, TreeRequest};

/// What the commit's tree says of one requested path.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Presence {
    Present,
    Absent,
    /// The API could not say (failure, or a listing cut short): git decides.
    Unknown,
}

/// Refuse the row when none of its sparse `paths` exists at `commit`. A scope
/// with some existing path is left to the clone, which narrows to those; so
/// is any answer the API could not give.
pub(super) async fn require_a_path(
    provider: &GitHubProvider,
    query: &GhCloneRepoQuery,
    pin: &Pin,
    request: &RequestContext,
) -> Result<(), GitError> {
    let Some(sparse) = Sparse::of(query) else {
        return Ok(());
    };
    let (owner, repo) = (pin.owner.as_str(), pin.repo.as_str());
    let (commit, label) = (pin.commit.as_str(), pin.label.as_str());
    // Siblings share one pinned listing. Keep distinct parents concurrent.
    let mut parents = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
    for path in sparse.paths() {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        parents.entry(parent).or_default().insert(name);
    }
    // One viable parent settles the precheck. Stop polling the
    // other listings once the checkout can proceed.
    use futures_util::StreamExt;
    let mut checks = parents
        .iter()
        .map(|(parent, names)| presence(provider, owner, repo, commit, parent, names, request))
        .collect::<futures_util::stream::FuturesUnordered<_>>();
    if checks.is_empty() {
        return Ok(());
    }
    while let Some(answer) = checks.next().await {
        if answer != Presence::Absent {
            return Ok(());
        }
    }
    let first = sparse.paths()[0].as_str();
    let directory = crate::gh_shared::locate_path_at(
        provider,
        &RepoPath {
            owner,
            repo,
            path: first,
            reference: Some(commit),
        },
        commit,
        request,
    )
    .await
    .map_or_else(String::new, |found| found.directory);
    let tree = RepoPath {
        owner,
        repo,
        path: &directory,
        reference: Some(commit),
    }
    .lead(octocode_runtime_base::id::ToolId::GhStructure)
    .build();
    let mut calls = serde_json::json!({"viewTree": tree});
    if query.ref_.is_none() {
        calls["viewRefs"] = ref_recovery(owner, repo);
    }
    let paths = sparse
        .paths()
        .iter()
        .map(|path| format!("\"{path}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let short = commit.get(..7).unwrap_or(commit);
    let at = if label == commit || label.is_empty() {
        short.to_owned()
    } else {
        format!("{label} ({short})")
    };
    Err(GitError {
        calls: Some(Box::new(calls)),
        ..GitError::new(
            ErrorCode::NotFound,
            format!("Path does not exist: {paths} in {owner}/{repo} at {at}; nothing was cloned."),
        )
    })
}

/// Whether the parent tree at `commit` contains any of the requested names.
async fn presence(
    provider: &GitHubProvider,
    owner: &str,
    repo: &str,
    commit: &str,
    parent: &str,
    names: &std::collections::BTreeSet<&str>,
    request: &RequestContext,
) -> Presence {
    let reference = if parent.is_empty() {
        commit.to_owned()
    } else {
        format!("{commit}:{parent}")
    };
    let tree = TreeRequest {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
        reference,
        recursive: false,
    };
    match provider.transport.get_tree(&tree, request).await {
        Ok(tree)
            if tree
                .tree
                .iter()
                .any(|entry| names.contains(entry.path.as_str())) =>
        {
            Presence::Present
        }
        Ok(tree) if tree.truncated => Presence::Unknown,
        Ok(_) => Presence::Absent,
        // A 404 or 422: the parent is no folder at the commit.
        Err(error) if matches!(error.status, Some(404 | 422)) => Presence::Absent,
        Err(_) => Presence::Unknown,
    }
}
