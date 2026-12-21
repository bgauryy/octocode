//! artifactSearch's release-tag and commit checks through a row's GitHub transport.
use super::{GitHubServices, ResponseAccess};
use octocode_github::{ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext};
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::policy::path::withheld_text_by_default;
use octocode_runtime_base::security::ContentSecurity;
use octocode_tool_packages::artifact::CheckFailure;

/// Release-tag checks through a row's GitHub transport (see
/// [`GitHubServices::release_tags`]).
pub(crate) struct ReleaseTagCheck<'a> {
    pub(super) services: &'a GitHubServices,
    pub(super) context: &'a ExecutionContext,
    pub(super) access: &'a ResponseAccess,
}

/// Why a check's request could not be built. A token GitHub refused earlier in
/// this process is GitHub's refusal, as it was for the call that met it.
fn unprepared(error: &ProviderError) -> CheckFailure {
    match error.kind {
        ProviderErrorKind::Authentication => CheckFailure::provider(error),
        _ => CheckFailure::Request,
    }
}

impl ReleaseTagCheck<'_> {
    /// Why GitHub did not answer the check `request` was built for.
    fn failed(&self, request: &RequestContext, error: &ProviderError) -> CheckFailure {
        self.services
            .check_failed(self.context, self.access, request, error);
        CheckFailure::provider(error)
    }
}

impl octocode_tool_packages::artifact::ReleaseTags for ReleaseTagCheck<'_> {
    fn tag_commit<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        tag: &'a str,
        keep_absent: Option<std::time::Duration>,
    ) -> octocode_tool_packages::artifact::TagCommitFuture<'a> {
        Box::pin(async move {
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            // A tag ref, not `commits/{tag}`: a branch of the same name is
            // no release tag.
            self.services
                .provider
                .transport
                .tag_commit(owner, repo, tag, keep_absent, &request)
                .await
                .map_err(|error| self.failed(&request, &error))
        })
    }

    fn tag_refs<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
    ) -> octocode_tool_packages::artifact::TagRefsFuture<'a> {
        Box::pin(async move {
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            self.services
                .provider
                .transport
                .repository_tag_refs(owner, repo, "", &request)
                .await
                .map_err(|error| self.failed(&request, &error))
        })
    }

    fn tag_commits<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        tags: &'a [octocode_github::TagRef],
    ) -> octocode_tool_packages::artifact::TagCommitsFuture<'a> {
        Box::pin(async move {
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            self.services
                .provider
                .transport
                .tag_commits(owner, repo, tags, &request)
                .await
                .map_err(|error| self.failed(&request, &error))
        })
    }

    fn commit_check<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        commit: &'a str,
    ) -> octocode_tool_packages::artifact::CommitFuture<'a> {
        use octocode_tool_packages::artifact::CommitCheck;
        Box::pin(async move {
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            match self
                .services
                .provider
                .transport
                .commit_sha(owner, repo, commit, &request)
                .await
            {
                Ok(_) if request.followed_rename(owner, repo) => {
                    // The redirect names the repository's id, not its new
                    // name: the repository's metadata names it. A read that
                    // fails leaves the target unnamed, not the check failed.
                    let to = octocode_tool_github::gh_shared::canonical_repo(
                        &self.services.provider,
                        owner,
                        repo,
                        &request,
                        octocode_tool_github::gh_shared::RenameCheck::Redirected,
                    )
                    .await
                    .ok()
                    .flatten()
                    .map(|(owner, repo)| format!("{owner}/{repo}"));
                    Ok(CommitCheck::FoundAfterRedirect { to })
                }
                Ok(_) => Ok(CommitCheck::Found),
                Err(error) if error.reason == Some(ProviderErrorReason::RefNotFound) => {
                    Ok(CommitCheck::Missing)
                }
                Err(error) if error.reason == Some(ProviderErrorReason::RepositoryNotFound) => {
                    Ok(CommitCheck::RepositoryMissing)
                }
                Err(error) => Err(self.failed(&request, &error)),
            }
        })
    }

    fn tree_files<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        commit: &'a str,
    ) -> octocode_tool_packages::artifact::TreeFilesFuture<'a> {
        use octocode_tool_packages::artifact::TreeFiles;
        Box::pin(async move {
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            let tree = self
                .services
                .provider
                .transport
                .get_tree(
                    &octocode_github::TreeRequest {
                        owner: owner.to_owned(),
                        repo: repo.to_owned(),
                        reference: commit.to_owned(),
                        recursive: true,
                    },
                    &request,
                )
                .await
                .map_err(|error| self.failed(&request, &error))?;
            Ok(TreeFiles {
                paths: tree
                    .tree
                    .into_iter()
                    .filter(|entry| entry.kind == "blob")
                    .map(|entry| entry.path)
                    .collect(),
                truncated: tree.truncated,
            })
        })
    }

    fn file_text<'a>(
        &'a self,
        owner: &'a str,
        repo: &'a str,
        commit: &'a str,
        path: &'a str,
    ) -> octocode_tool_packages::artifact::FileTextFuture<'a> {
        // The rules of every GitHub file read: a withheld name (the path's
        // or its link target's) is never asked for, bytes that are no text
        // are none, and text leaves redacted by the name it was read at.
        let withheld = |name: &str| withheld_text_by_default(name, None, None);
        Box::pin(async move {
            if withheld(path) {
                return Ok(None);
            }
            let request = self
                .services
                .resolve_request(self.context, self.access)
                .await
                .map_err(|error| unprepared(&error))?;
            let read = self
                .services
                .provider
                .get_file_bytes_following_links(
                    &octocode_github::ContentRequest {
                        owner: owner.to_owned(),
                        repo: repo.to_owned(),
                        path: path.to_owned(),
                        reference: Some(commit.to_owned()),
                    },
                    &request,
                    &withheld,
                )
                .await;
            let (read, target) = match read {
                Ok(Ok(read)) => read,
                Ok(Err(_withheld_target)) => return Ok(None),
                Err(error) if error.kind == ProviderErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(self.failed(&request, &error)),
            };
            let security = ContentSecurity::new();
            if read.bytes.len() > security.limits().whole_source {
                return Ok(None);
            }
            let Ok(text) = octocode_tool_github::gh_shared::text::file_text(&read.bytes) else {
                return Ok(None);
            };
            let name = target.as_deref().unwrap_or(path);
            let shown = security.sanitize_text(&text, Some(std::path::Path::new(name)));
            Ok(Some(shown.content.into_owned()))
        })
    }
}
