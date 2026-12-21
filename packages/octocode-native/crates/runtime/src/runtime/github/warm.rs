//! The batch warm-up: before a batch's rows run, what they share is asked
//! once instead of once per row.
//! - ghGetFileContent: each repository ref they name resolves once, and the
//!   files of one repository ref are read together in one GraphQL request
//!   ([`octocode_github::GitHubProvider::warm_files_at_commits`]): a lone
//!   file too, whose folder's tree (its symlink check) and bytes come back in
//!   that one request instead of two REST reads. Files at a ref that is no
//!   commit SHA are read beside its resolution, not after it
//!   ([`octocode_github::GitHubProvider::warm_files_at_refs`]).
//! - ghGetHistoryItem: the first pages of the pull requests GraphQL serves
//!   (two or more) are read in one aliased request
//!   ([`gh_get_history_item::warm_pull_requests`]), and movable refs shared
//!   across compare or multi-batch commit rows resolve once.
//! - ghStructure / ghSearchCode / ghCloneRepo: a repository ref named by two
//!   or more rows resolves once.
//!
//! Rows read the answers through their request context, which falls back to
//! its own request for anything the warm-up did not answer.
use super::{ExecutionContext, GitHubServices, ResponseAccess};
use futures_util::future::join_all;
use octocode_github::{RefMemo, SettleOnDrop};
use octocode_runtime_base::{id::ToolId, policy::path::PathPolicy, security::CheckedQuery};
use octocode_tool_github::{
    gh_clone_repo, gh_get_file_content, gh_get_history_item, gh_search_code, gh_search_repo,
    gh_structure,
};
use std::sync::Arc;

/// One batch's warm-up: what its rows share and the memo they read it from.
pub(crate) struct BatchWarm {
    pub(super) memo: Arc<RefMemo>,
    /// Refs to resolve, one per repository ref as the first row spelled it.
    refs: Vec<gh_get_file_content::WarmTarget>,
    /// Repository pages (`GET /repos/{owner}/{repo}`) shared across rows.
    repositories: Vec<(String, String)>,
    /// Files read together: each group's repository ref and its paths.
    files: Vec<(gh_get_file_content::WarmTarget, Vec<String>)>,
    /// Pull-request rows whose first pages are read together.
    pull_requests: Vec<gh_get_history_item::PullRequestWarm>,
}

impl BatchWarm {
    /// The warm-up of `queries`; `None` when its rows share nothing to ask once.
    pub(crate) fn plan(tool: ToolId, queries: &[CheckedQuery], paths: &PathPolicy) -> Option<Self> {
        match tool {
            ToolId::GhGetFileContent => Self::file_reads(queries, paths),
            ToolId::GhGetHistoryItem => Self::history_reads(queries),
            ToolId::GhStructure => Self::shared_refs(queries, |query| {
                gh_structure::warm_target(query).into_iter()
            }),
            ToolId::GhSearchCode => Self::search_code(queries),
            ToolId::GhSearchHistory => Self::search_history(queries),
            ToolId::GhSearchRepo => {
                Self::shared_repositories(queries, gh_search_repo::warm_repository)
            }
            ToolId::GhCloneRepo => Self::shared_refs(queries, |query| {
                gh_clone_repo::warm_target(query).into_iter()
            }),
            _ => None,
        }
    }

    fn count_shared_repositories(
        queries: &[CheckedQuery],
        repo_of: impl Fn(&serde_json::Value) -> Option<(String, String)>,
    ) -> Vec<(String, String)> {
        if queries.len() < 2 {
            return Vec::new();
        }
        let mut counts: Vec<((String, String), usize)> = Vec::new();
        for (owner, repo) in queries.iter().filter_map(|query| repo_of(query)) {
            match counts.iter_mut().find(|((known_owner, known_repo), _)| {
                known_owner.eq_ignore_ascii_case(&owner) && known_repo.eq_ignore_ascii_case(&repo)
            }) {
                Some((_, count)) => *count += 1,
                None => counts.push(((owner, repo), 1)),
            }
        }
        counts
            .into_iter()
            .filter_map(|(target, count)| (count > 1).then_some(target))
            .collect()
    }

    fn shared_repositories(
        queries: &[CheckedQuery],
        repo_of: impl Fn(&serde_json::Value) -> Option<(String, String)>,
    ) -> Option<Self> {
        let repositories = Self::count_shared_repositories(queries, repo_of);
        (!repositories.is_empty()).then(|| Self {
            memo: Arc::new(RefMemo::new()),
            refs: Vec::new(),
            repositories,
            files: Vec::new(),
            pull_requests: Vec::new(),
        })
    }

    fn search_code(queries: &[CheckedQuery]) -> Option<Self> {
        let refs = Self::count_shared_refs(queries, gh_search_code::warm_targets);
        let repositories =
            Self::count_shared_repositories(queries, gh_search_code::warm_repository);
        (!refs.is_empty() || !repositories.is_empty()).then(|| Self {
            memo: Arc::new(RefMemo::new()),
            refs,
            repositories,
            files: Vec::new(),
            pull_requests: Vec::new(),
        })
    }

    fn search_history(queries: &[CheckedQuery]) -> Option<Self> {
        use octocode_contract_types::GhSearchHistoryQuery;

        let parse = |query: &serde_json::Value| {
            serde_json::from_value::<GhSearchHistoryQuery>(query.clone()).ok()
        };
        let refs = Self::count_shared_refs(queries, |query| {
            let Some(GhSearchHistoryQuery::Commit3(row)) = parse(query) else {
                return None;
            };
            let owner = row.owner.as_str();
            let repo = row.repo.as_str();
            if owner.is_empty() || repo.is_empty() {
                return None;
            }
            let target = gh_get_file_content::WarmTarget {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
                reference: row.ref_.as_ref().map(|r| r.as_str().to_owned()),
                path: String::new(),
            };
            target.resolves().then_some(target)
        });
        let repositories = Self::count_shared_repositories(queries, |query| {
            let (owner, repo) = match parse(query)? {
                GhSearchHistoryQuery::PullRequest(row) => (
                    row.owner.as_deref()?.to_owned(),
                    row.repo.as_deref()?.to_owned(),
                ),
                GhSearchHistoryQuery::Issue(row) => {
                    (row.owner.as_str().to_owned(), row.repo.as_str().to_owned())
                }
                GhSearchHistoryQuery::CommitKeywords(row) => {
                    (row.owner.as_str().to_owned(), row.repo.as_str().to_owned())
                }
                GhSearchHistoryQuery::Commit3(row) => {
                    if row
                        .ref_
                        .as_ref()
                        .is_some_and(|r| octocode_github::is_full_sha(r.as_str()))
                    {
                        return None;
                    }
                    (row.owner.as_str().to_owned(), row.repo.as_str().to_owned())
                }
                // Runs, alerts and diff searches read no search index and
                // follow no rename a batch would share.
                GhSearchHistoryQuery::WorkflowRun(_)
                | GhSearchHistoryQuery::CodeScanningAlert(_)
                | GhSearchHistoryQuery::DependabotAlert(_)
                | GhSearchHistoryQuery::Diff(_) => return None,
            };
            (!owner.is_empty() && !repo.is_empty()).then_some((owner, repo))
        });
        (!refs.is_empty() || !repositories.is_empty()).then(|| Self {
            memo: Arc::new(RefMemo::new()),
            refs,
            repositories,
            files: Vec::new(),
            pull_requests: Vec::new(),
        })
    }

    fn count_shared_refs<I>(
        queries: &[CheckedQuery],
        targets_of: impl Fn(&serde_json::Value) -> I,
    ) -> Vec<gh_get_file_content::WarmTarget>
    where
        I: IntoIterator<Item = gh_get_file_content::WarmTarget>,
    {
        if queries.len() < 2 {
            return Vec::new();
        }
        let mut counts: Vec<(gh_get_file_content::WarmTarget, usize)> = Vec::new();
        for query in queries {
            let mut row_seen: Vec<gh_get_file_content::WarmTarget> = Vec::new();
            for target in targets_of(query) {
                if row_seen.iter().any(|known| known.same_ref(&target)) {
                    continue;
                }
                row_seen.push(target.clone());
                match counts.iter_mut().find(|(known, _)| known.same_ref(&target)) {
                    Some((_, count)) => *count += 1,
                    None => counts.push((target, 1)),
                }
            }
        }
        counts
            .into_iter()
            .filter_map(|(target, count)| (count > 1).then_some(target))
            .collect()
    }

    fn shared_refs<I>(
        queries: &[CheckedQuery],
        targets_of: impl Fn(&serde_json::Value) -> I,
    ) -> Option<Self>
    where
        I: IntoIterator<Item = gh_get_file_content::WarmTarget>,
    {
        let refs = Self::count_shared_refs(queries, targets_of);
        (!refs.is_empty()).then(|| Self {
            memo: Arc::new(RefMemo::new()),
            refs,
            repositories: Vec::new(),
            files: Vec::new(),
            pull_requests: Vec::new(),
        })
    }

    fn file_reads(queries: &[CheckedQuery], paths: &PathPolicy) -> Option<Self> {
        let mut refs: Vec<gh_get_file_content::WarmTarget> = Vec::new();
        let mut files: Vec<(gh_get_file_content::WarmTarget, Vec<String>)> = Vec::new();
        for target in queries.iter().filter_map(|query| {
            gh_get_file_content::warm_target(query, |path| paths.withholds_repository_file(path))
        }) {
            match files.iter_mut().find(|(known, _)| known.same_ref(&target)) {
                Some((_, paths)) => {
                    if !paths.contains(&target.path) {
                        paths.push(target.path.clone());
                    }
                }
                None => files.push((target.clone(), vec![target.path.clone()])),
            }
            // One resolution per repository ref, as the first row spelled it.
            if target.resolves() && !refs.iter().any(|known| known.same_ref(&target)) {
                refs.push(target);
            }
        }
        if refs.is_empty() && files.is_empty() {
            return None;
        }
        let memo = if files.is_empty() {
            RefMemo::new()
        } else {
            RefMemo::new().warming_files()
        };
        Some(Self {
            memo: Arc::new(memo),
            refs,
            repositories: Vec::new(),
            files,
            pull_requests: Vec::new(),
        })
    }

    fn history_reads(queries: &[CheckedQuery]) -> Option<Self> {
        let mut pull_requests: Vec<gh_get_history_item::PullRequestWarm> = Vec::new();
        for warm in queries
            .iter()
            .filter_map(|query| gh_get_history_item::PullRequestWarm::of(query))
        {
            // A duplicate row sends the same read: its fill answers it.
            if !pull_requests.iter().any(|known| known.same_read(&warm)) {
                pull_requests.push(warm);
            }
        }
        if pull_requests.len() <= 1 {
            pull_requests.clear();
        }
        let refs = Self::count_shared_refs(queries, |query| {
            gh_get_history_item::warm_ref_target(query).into_iter()
        });
        if pull_requests.is_empty() && refs.is_empty() {
            return None;
        }
        let memo = if pull_requests.is_empty() {
            RefMemo::new()
        } else {
            RefMemo::new().warming_pull_requests()
        };
        Some(Self {
            memo: Arc::new(memo),
            refs,
            repositories: Vec::new(),
            files: Vec::new(),
            pull_requests,
        })
    }

    /// Settles the memo when dropped, so no row waits on a warm-up that ended.
    pub(crate) fn settling(&self) -> SettleOnDrop {
        SettleOnDrop(self.memo.clone())
    }

    /// The memo the rows read, for tests that watch what a warm-up leaves it.
    #[cfg(test)]
    pub(crate) fn memo(&self) -> &Arc<RefMemo> {
        &self.memo
    }
}

impl GitHubServices {
    /// Asks what the batch's rows share once. Anything it cannot answer is
    /// left to the rows.
    pub(crate) fn warm(
        &self,
        warm: &BatchWarm,
        context: &ExecutionContext,
        handle: &tokio::runtime::Handle,
        access: &ResponseAccess,
    ) {
        // No memo on this context: the warm-up must not wait on itself.
        let Ok(request) = self.request_context(context, handle, access) else {
            return;
        };
        handle.block_on(async {
            let request = &request;
            // Files at a ref are read beside the ref's resolution, through
            // the commit the ref names then: they wait on no resolution.
            let at_refs = warm
                .files
                .iter()
                .filter(|(target, _)| target.resolves())
                .map(|(target, paths)| {
                    (
                        target,
                        octocode_github::FilesAtRef {
                            owner: &target.owner,
                            repo: &target.repo,
                            reference: target.reference.as_deref(),
                            paths,
                        },
                    )
                })
                .collect::<Vec<_>>();
            let ref_groups = at_refs
                .iter()
                .map(|(_, group)| group.clone())
                .collect::<Vec<_>>();
            let (resolved, repo_pages, ahead) = tokio::join!(
                join_all(warm.refs.iter().map(|target| async move {
                    let sha = self
                        .provider
                        .resolve_reference(
                            &target.owner,
                            &target.repo,
                            target.reference.as_deref(),
                            request,
                        )
                        .await;
                    (target, sha)
                })),
                join_all(warm.repositories.iter().map(|(owner, repo)| async move {
                    let page = self
                        .provider
                        .transport
                        .warm_repository_page(owner, repo, request)
                        .await;
                    (owner, repo, page)
                })),
                self.provider.warm_files_at_refs(&ref_groups, request)
            );
            let commit_of = |target: &gh_get_file_content::WarmTarget| match &target.reference {
                Some(sha) if !target.resolves() => Some(sha.to_ascii_lowercase()),
                _ => resolved
                    .iter()
                    .find(|(known, _)| known.same_ref(target))
                    .and_then(|(_, sha)| sha.as_ref().ok().cloned()),
            };
            // A ref whose read beside its resolution GraphQL failed is not
            // asked again at its commit: its rows read by REST.
            let unanswered = |target: &gh_get_file_content::WarmTarget| {
                ahead
                    .unanswered
                    .iter()
                    .any(|&group| at_refs[group].0.same_ref(target))
            };
            // Nor is a file that read answered at the very commit its ref
            // resolved to: the same question has the same answer there. One
            // that answered of another commit (the ref moved in between)
            // proves nothing at this one.
            let spoken_for =
                |target: &gh_get_file_content::WarmTarget, path: &str, commit: &str| {
                    at_refs.iter().enumerate().any(|(group, (read, _))| {
                        read.same_ref(target) && ahead.spoke_for(group, path, commit)
                    })
                };
            let mut commits = warm
                .files
                .iter()
                .filter(|(target, _)| !unanswered(target))
                .filter_map(|(target, paths)| {
                    let commit = commit_of(target)?;
                    let paths = paths
                        .iter()
                        .filter(|path| !spoken_for(target, path, &commit))
                        .cloned()
                        .collect::<Vec<_>>();
                    (!paths.is_empty()).then_some((target, paths, commit))
                })
                .collect::<Vec<_>>();
            if self.persistent && ahead.refused.is_none() {
                for (target, paths, commit) in &mut commits {
                    let group = octocode_github::FilesAtCommit {
                        owner: &target.owner,
                        repo: &target.repo,
                        commit,
                        paths,
                    };
                    let reused = gh_structure::materialize::reuse_snapshot(
                        &self.home,
                        &self.provider,
                        &group,
                        request,
                        &warm.memo,
                    )
                    .await;
                    paths.retain(|path| !reused.contains(path));
                }
            }
            let groups = commits
                .iter()
                .map(|(target, paths, commit)| octocode_github::FilesAtCommit {
                    owner: &target.owner,
                    repo: &target.repo,
                    commit,
                    paths,
                })
                .collect::<Vec<_>>();
            // A credential the origin refused is refused on every row's read:
            // each reports this refusal instead of sending it again. What the
            // read beside the resolutions kept at their commits sends nothing.
            let refused = match ahead.refused {
                Some(refused) => Some(refused),
                None => self.provider.warm_files_at_commits(&groups, request).await,
            };
            if let Some(refused) = refused {
                warm.memo.record_files_refused(refused);
            }
            if !warm.pull_requests.is_empty() {
                gh_get_history_item::warm_pull_requests(
                    &self.provider.transport,
                    &warm.pull_requests,
                    &warm.memo,
                    request,
                )
                .await;
            }
            for (target, sha) in resolved {
                warm.memo.record_ref(
                    &target.owner,
                    &target.repo,
                    target.reference.as_deref(),
                    sha,
                );
            }
            for (owner, repo, page) in repo_pages {
                warm.memo.record_repository_page(owner, repo, page);
            }
            warm.memo.observed_by(request);
            warm.memo.refs_known();
        });
        access.collect(&request);
    }
}

#[cfg(test)]
mod tests;
