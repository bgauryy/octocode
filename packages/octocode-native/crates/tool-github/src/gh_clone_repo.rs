//! Durable, blob-filtered GitHub checkout materialization through the system Git baseline.
mod checkout;
mod evict;
mod git;
pub mod history;
mod pin;
mod plan;
mod precheck;
mod recovery;
pub mod storage;
mod validate;

use octocode_contract_types::{ErrorCode, GhCloneRepoQuery};
use octocode_github::{GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::policy::PolicyError;
use pin::pin;
#[cfg(test)]
use plan::execute_clone;
use plan::{execute_prepared, prepare_clone};
use serde::Serialize;
use std::sync::Arc;
use std::time::Instant;
use validate::validate_query;

use crate::gh_git::{GitContext, GitError, GitRunRequest, GitSetup, PROACTIVE_AUTH_FLOOR, control};

/// Clone storage is an execution prerequisite, before provider or Git work.
pub fn require_persistent_storage(enabled: bool) -> Result<(), GitError> {
    if enabled {
        Ok(())
    } else {
        Err(GitError::new(
            ErrorCode::PersistentStorageDisabled,
            "Clone requires persistent local storage. Set storage.mode=\"persistent\" or OCTOCODE_STORAGE_MODE=persistent to use ghCloneRepo.",
        ))
    }
}

/// The requested sparse checkout: repo-relative paths in request order,
/// duplicates removed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Sparse {
    paths: Vec<String>,
}

impl Sparse {
    fn of(query: &GhCloneRepoQuery) -> Option<Self> {
        if query.paths.is_empty() {
            return None;
        }
        let mut paths = Vec::<String>::new();
        for path in &query.paths {
            if !paths.iter().any(|known| known == path.as_str()) {
                paths.push(path.to_string());
            }
        }
        Some(Self { paths })
    }

    pub(crate) fn paths(&self) -> &[String] {
        &self.paths
    }

    /// Destination identity: the sorted path set ignores request order.
    pub(crate) fn key(&self) -> String {
        let mut sorted: Vec<_> = self.paths.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        sorted.join("\n")
    }
}

/// Where the checkout lives and what it holds; owner/repo are the caller's
/// own input. The row states it flat, beside `bytes` and `fileCount`, as
/// every tool states its commit: only what a next step uses.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneLocation {
    /// The checkout directory the local tools take.
    pub path: String,
    pub commit_sha: String,
    /// The branch or tag resolved to `commitSha`; absent when the request's
    /// `ref` names it or named the commit.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub ref_: Option<String>,
    /// The sparse scope the checkout holds: the requested paths on disk, in
    /// request order (a withheld credential file is in `skipped` alone),
    /// stated only when it is not every requested path; absent on a full
    /// checkout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    /// Repository symlinks in the checkout, each a plain file holding its
    /// link target; absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symlinks: Option<Vec<String>>,
    /// Credential-named files (`.env`, keys, ...) in scope that the checkout
    /// leaves out, as ghStructure materialize does; absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Vec<String>>,
    /// When the checkout of this commit was cloned. Never served:
    /// `commitSha` pins what it holds, whenever it was fetched.
    #[serde(skip)]
    pub cloned_at: Option<String>,
    /// The checkout was already on disk, verified unchanged, and nothing was
    /// fetched: `cloned_at` is its first clone. Never served, as above.
    #[serde(skip)]
    pub reused: bool,
    /// Whether the runtime permits language servers to load fetched
    /// projects: stated only when it does (absent, lspSearch there is
    /// refused, as the tool description says).
    #[serde(skip_serializing_if = "is_false")]
    pub lsp_trust_fetched_code: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneResult {
    pub bytes: u64,
    /// Regular files the checkout holds outside `.git` (symlinks not
    /// counted): the sparse `paths` scope's files, or the whole tree's.
    #[serde(rename = "fileCount")]
    pub files: u64,
    #[serde(flatten)]
    pub location: CloneLocation,
    /// Continuations into the local tools on the checkout.
    #[serde(
        flatten,
        serialize_with = "octocode_runtime_base::response::result::serialize_calls"
    )]
    pub calls: Option<serde_json::Value>,
    /// Per-call facts the checkout follows from (a repository rename).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// The repository metadata lookup returned 404: name the repository instead
/// of the internal-sounding `clone.defaultBranchUnavailable` that cloning
/// without metadata would report.
pub fn repository_not_found(query: &GhCloneRepoQuery) -> GitError {
    let (owner, repo) = (query.owner.as_str(), query.repo.as_str());
    GitError {
        hints: vec![crate::gh_shared::REPOSITORY_SEARCH_HINT.to_owned()],
        calls: Some(Box::new(crate::gh_shared::repository_recovery(
            Some(owner),
            repo,
        ))),
        ..GitError::new(
            ErrorCode::NotFound,
            crate::gh_shared::repository_not_found_message(owner, repo),
        )
    }
}

/// Why a ghCloneRepo row failed: the clone's own error, or a GitHub
/// credential the API rejected.
#[derive(Debug)]
pub enum CloneFailure {
    Clone(GitError),
    Provider(ProviderError),
}

impl From<GitError> for CloneFailure {
    /// A clone error a provider failure caused is that provider failure.
    fn from(error: GitError) -> Self {
        match error.upstream {
            Some(upstream) => Self::Provider(*upstream),
            None => Self::Clone(error),
        }
    }
}

/// Run one ghCloneRepo row. One API answer pins the checkout before git
/// runs: the commit the requested ref (else the default branch) names, read
/// with the caller's own credential ([`pin`](fn@pin)). The checkout is keyed by that
/// commit under the repository's canonical name, so a branch that moved is
/// checked out again, and one commit reached by branch, abbreviated or full
/// SHA, or an old repository name shares one checkout.
pub async fn run(
    provider: &GitHubProvider,
    query: &GhCloneRepoQuery,
    request: Result<&RequestContext, ProviderError>,
    setup: &Arc<GitSetup>,
) -> Result<CloneResult, CloneFailure> {
    require_persistent_storage(setup.config.persistent)?;
    let provider = GitHubProvider {
        transport: provider.transport.clone(),
    };
    let provider = &provider;
    let request = request.map_err(CloneFailure::Provider)?;
    validate_query(query).map_err(CloneFailure::Clone)?;
    // Git and the clones root need no commit: they are set up on the
    // blocking pool while the runtime thread sends the pin and the API
    // answers it. The pin's failure comes first, as it did when the setup
    // waited for it.
    let (pin, prepared) = futures_util::future::join(
        pin(provider, query, request),
        setup.off_runtime(prepare_clone),
    )
    .await;
    let pin = pin?;
    let version = prepared.map_err(CloneFailure::from)?;
    // A private repository answers git's anonymous first request 401: a git
    // that can sends the credential with it instead, sparing that round trip
    // on each network step. A public one is fetched anonymously first, as
    // GitHub serves it.
    let proactive_auth = pin.private && version >= PROACTIVE_AUTH_FLOOR;
    let decode = |error: octocode_contract_types::error::ConversionError| {
        CloneFailure::Clone(GitError::new(ErrorCode::InvalidInput, error.to_string()))
    };
    let pinned = GhCloneRepoQuery {
        owner: pin.owner.parse().map_err(decode)?,
        repo: pin.repo.parse().map_err(decode)?,
        ref_: Some(pin.commit.parse().map_err(decode)?),
        ..query.clone()
    };
    // Before git fetches any history: a scope none of whose paths the pinned
    // commit has is refused by the API's own trees.
    precheck::require_a_path(provider, query, &pin, request)
        .await
        .map_err(CloneFailure::Clone)?;
    // The clone itself (lock, fetch, checkout, verification) blocks for as
    // long as git runs: off the runtime thread, so other requests go on.
    let mut result = setup
        .off_runtime(move |context| {
            let context = GitContext {
                proactive_auth,
                git_limiter: context.git_limiter.clone(),
                ..*context
            };
            execute_prepared(&pinned, &context)
        })
        .await
        .map_err(CloneFailure::from)?;
    result.location.ref_ = query.ref_.is_none().then_some(pin.label);
    if pin.renamed {
        result.warnings.push(crate::gh_shared::renamed_warning(
            query.owner.as_str(),
            query.repo.as_str(),
            &(pin.owner, pin.repo),
        ));
    }
    Ok(result)
}

/// A path the policy denies, under the flat code the local tools share
/// ([`PolicyError::shared_code`]), so it gets their recovery hints.
fn policy_denied(error: PolicyError) -> GitError {
    GitError::new(error.shared_code(), error.message)
}

fn check_control(context: &GitContext<'_>) -> Result<(), GitError> {
    if Instant::now() >= context.deadline {
        return Err(GitError::new(
            ErrorCode::Timeout,
            "Clone execution exceeded its deadline",
        ));
    }
    context
        .cancellation
        .check()
        .map_err(|_| GitError::new(ErrorCode::Cancelled, "Clone execution was cancelled"))
}

/// Movable ref `query` resolves before checking out a commit.
pub fn warm_target(query: &serde_json::Value) -> Option<crate::gh_shared::WarmTarget> {
    let query = <GhCloneRepoQuery as serde::Deserialize>::deserialize(query).ok()?;
    let target = crate::gh_shared::WarmTarget {
        owner: query.owner.to_string(),
        repo: query.repo.to_string(),
        reference: query.ref_.as_ref().map(|r| r.as_str().to_owned()),
        path: String::new(),
    };
    target.resolves().then_some(target)
}

fn hash(value: &str, characters: usize) -> String {
    let mut digest = octocode_engine::digest::HashWriter::default();
    digest.update(value.as_bytes());
    let encoded = hex::encode(digest.finalize());
    encoded.get(..characters).unwrap_or(&encoded).to_owned()
}

#[cfg(test)]
mod tests;
