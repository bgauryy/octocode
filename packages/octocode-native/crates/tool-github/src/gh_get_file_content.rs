mod access;
pub mod errors;
pub mod leads;
mod lfs;
mod shape;

use octocode_contract_types::{ErrorCode, GhGetFileContentQuery};

use octocode_tools_shared::page_memo::{Computed, PageMemo};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

use crate::gh_shared::{GhFailure, locate_path, missing_path};
use octocode_github::{ContentRequest, GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::response::result::ToolData;
use octocode_runtime_base::security::scan::ContentScan;
use octocode_tools_shared::source_view::RegexFallback;
use shape::{Fetched, shape};

pub use crate::gh_shared::WarmTarget;

/// The ref and path `query` reads ([`run`]), when it reads one: a valid
/// first-page read of a path inside the repository at a branch, tag, SHA or
/// the default branch. `None` for anything else (a path the policy withholds
/// included), which the row handles itself.
pub fn warm_target(query: &Value, withholds: impl Fn(&str) -> bool) -> Option<WarmTarget> {
    let query: GhGetFileContentQuery = serde::Deserialize::deserialize(query).ok()?;
    if access::progress(&query).is_some_and(|progress| progress.offset != 0) {
        return None;
    }
    let path = crate::gh_shared::listing_path(access::path(&query)).ok()?;
    // A withheld path is refused by the row before any request.
    (!path.is_empty() && !withholds(&path)).then(|| WarmTarget {
        owner: access::owner(&query).to_owned(),
        repo: access::repo(&query).to_owned(),
        reference: access::reference(&query).map(str::to_owned),
        path,
    })
}

/// One read's result. The wire row is flat: the read file's fields beside
/// `owner`/`repo` (a query reads one path).
#[derive(Clone, Debug, Serialize)]
pub struct GhGetFileContentResult {
    pub owner: String,
    pub repo: String,
    #[serde(flatten)]
    pub file: GhGetFileContentFile,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhGetFileContentFile {
    #[serde(flatten)]
    pub content: octocode_tools_shared::source_view::LocalFetchResult,
    /// Commit the read was pinned to (a branch or default-branch ref resolves
    /// to its current SHA; continuations reuse it).
    pub commit_sha: String,
    /// The file a repository symlink at the read path points to: the bytes
    /// are that file's, judged by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symlink_target: Option<String>,
    /// The `matchString` entries, as written, that matched nothing while
    /// others matched (first page only). A read no entry matched states it
    /// by its `empty` status alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_not_found: Option<Vec<String>>,
    #[serde(
        flatten,
        serialize_with = "octocode_runtime_base::response::result::serialize_calls"
    )]
    pub calls: Option<Value>,
}

/// What shapes a fetched body, owned, so a ranked read shapes it on a
/// blocking worker: the scanner `S` (production's `ContentSecurity`) with
/// the call's context (its cancellation) and the selection runtime a ranked
/// read judges with.
#[derive(Clone)]
pub struct Shaping<S> {
    pub security: S,
    pub context: octocode_runtime_base::execution::ExecutionContext,
}

/// Run one ghGetFileContent row: the read, or the failure with its one
/// recovery (a missing path walks to the case-corrected file or the nearest
/// existing directory). A symlink is followed to its file; a target
/// `withholds` refuses comes back as `Ok(Err(target))`, with none of its
/// bytes asked for.
pub async fn run<S: ContentScan + Clone + Send + Sync + 'static>(
    provider: &GitHubProvider,
    query: &GhGetFileContentQuery,
    request: Result<&RequestContext, ProviderError>,
    window: Option<usize>,
    shaping: Shaping<S>,
    withholds: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Result<ToolData, String>, GhFailure> {
    run_with(
        provider,
        query,
        request,
        window,
        shaping,
        withholds,
        &RegexFallback::Allowed,
    )
    .await
}

/// [`run`] with `fallback`: whether an entry of a literal `matchString` no
/// line holds as text may read as the regex it holds. The caller that saw
/// the request's own fields passes [`RegexFallback::Off`] when it sent
/// `regexEngine`.
pub async fn run_with<S: ContentScan + Clone + Send + Sync + 'static>(
    provider: &GitHubProvider,
    query: &GhGetFileContentQuery,
    request: Result<&RequestContext, ProviderError>,
    window: Option<usize>,
    shaping: Shaping<S>,
    withholds: &(dyn Fn(&str) -> bool + Sync),
    fallback: &RegexFallback,
) -> Result<Result<ToolData, String>, GhFailure> {
    let resolved = resolved_at(query).map_err(|error| errors::failure(error, query, None, None))?;
    let query = resolved.as_ref().unwrap_or(query);
    let request_context = request.map_err(|error| errors::failure(error, query, None, None))?;
    let mut read_commit = None;
    let again = shaping.clone();
    let error = match execute_with(
        provider,
        query,
        request_context,
        window,
        shaping,
        (withholds, fallback),
        &mut read_commit,
    )
    .await
    {
        Ok(Ok(result)) => {
            return file_read(&result)
                .map(Ok)
                .map_err(|error| errors::failure(error, query, None, None));
        }
        Ok(Err(target)) => return Ok(Err(target)),
        Err(error) => error,
    };
    if error.reason == Some(octocode_github::ProviderErrorReason::Submodule) {
        let failure = errors::failure(error, query, None, None);
        let mut at = errors::repo_path(query);
        at.reference = read_commit.as_deref().or(at.reference);
        return Err(
            crate::gh_shared::submodule_failure(provider, &at, request_context, failure).await,
        );
    }
    // A path failure comes after its ref resolved: its recovery leads pin
    // that commit, as the read's own continuations do, and name a renamed
    // repository as it is now.
    let scope = crate::gh_shared::read_failure_scope(
        provider,
        access::owner(query),
        access::repo(query),
        access::path(query),
        read_commit,
        error,
        request_context,
    )
    .await;
    let error = scope.error;
    let commit = scope.commit.as_deref();
    let asked = access::reference(query).map(str::to_owned);
    let canonical = scope
        .canonical
        .and_then(|(owner, repo)| crate::gh_shared::with_repo(query, &owner, &repo).ok());
    let renamed = canonical.is_some();
    let query = canonical.as_ref().unwrap_or(query);
    let at = crate::gh_shared::RepoPath {
        reference: commit.or(asked.as_deref()),
        ..errors::repo_path(query)
    };
    let found = if missing_path(&error, Some(at.path)) {
        locate_path(provider, &at, request_context)
            .await
            .map(|found| errors::Located { found, renamed })
    } else {
        None
    };
    // One file differs from the path only in case: it is read, at the commit
    // the failed read resolved, and the read says so. A path the policy
    // withholds is never read for another spelling of it.
    if let Some((path, said)) = found
        .as_ref()
        .and_then(|found| errors::one_spelling(&at, found))
        && !withholds(&path)
        && let Ok(query) = octocode_runtime_base::response::result::edited_query(
            query,
            &serde_json::json!({"path": path, "ref": at.reference}),
        )
    {
        match execute_with(
            provider,
            &query,
            request_context,
            window,
            again,
            (withholds, fallback),
            &mut None,
        )
        .await
        {
            Ok(Ok(read)) => {
                let mut read = file_read(&read)
                    .map_err(|error| errors::failure(error, &query, commit, None))?;
                octocode_runtime_base::response::paging::push_warnings(&mut read.data, [said]);
                return Ok(Ok(read));
            }
            // A quota or execution stop on the actual file supersedes the
            // spelling miss. Keep the provider's retry and cancellation facts.
            Err(error)
                if error.kind == octocode_github::ProviderErrorKind::RateLimited
                    || error.is_cancelled_or_timed_out() =>
            {
                return Err(errors::failure(error, &query, commit, None));
            }
            _ => {}
        }
    }
    let named = found.is_some();
    let mut failure = errors::failure(error, query, commit, found);
    // The message names the ref as asked; the leads pin its commit.
    if named {
        failure.message = at.not_found_message(asked.as_deref());
    }
    Err(crate::gh_shared::with_read_recovery(
        provider,
        failure,
        octocode_runtime_base::id::ToolId::GhGetFileContent,
        query,
        access::owner(query),
        access::repo(query),
        request_context,
    )
    .await)
}

/// The query with its `path` as the repository names it
/// ([`crate::gh_shared::listing_path`], the rule every GitHub tool
/// reads a repository path by), so the read, its continuations and its
/// recovery leads name one path; `None` when it already does. A path that
/// climbs above the root, or names only the root, is invalid input, refused
/// before any request.
fn resolved_at(
    query: &GhGetFileContentQuery,
) -> Result<Option<GhGetFileContentQuery>, ProviderError> {
    let path = crate::gh_shared::listing_path(access::path(query))?;
    if path.is_empty() {
        return Err(ProviderError::new(
            octocode_github::ProviderErrorKind::Validation,
            format!(
                "Path \"{}\" names the repository root, not a file.",
                access::path(query)
            ),
        ));
    }
    if path == access::path(query) {
        return Ok(None);
    }
    let mut resolved = query.clone();
    access::set_path(&mut resolved, &path)?;
    Ok(Some(resolved))
}

/// The read's status and source identity, including its resolved commit.
fn file_read(result: &GhGetFileContentResult) -> Result<ToolData, ProviderError> {
    let status = result.file.content.status.row_status();
    // The row flattens the shared read's result, so its judged content
    // stands where a local read's does.
    let judged = result.file.content.judged_leaves();
    let data = serde_json::to_value(result).map_err(|error| {
        ProviderError::new(
            octocode_github::ProviderErrorKind::Decode,
            error.to_string(),
        )
    })?;
    Ok(ToolData {
        status,
        judged,
        ..ToolData::from(data)
    })
}

#[cfg(test)]
pub(crate) async fn execute<S: ContentScan + Clone + Send + Sync + 'static>(
    provider: &GitHubProvider,
    query: &GhGetFileContentQuery,
    request_context: &RequestContext,
    window: Option<usize>,
    shaping: Shaping<S>,
    withholds: &(dyn Fn(&str) -> bool + Sync),
    read_commit: &mut Option<String>,
) -> Result<Result<GhGetFileContentResult, String>, ProviderError> {
    execute_with(
        provider,
        query,
        request_context,
        window,
        shaping,
        (withholds, &RegexFallback::Allowed),
        read_commit,
    )
    .await
    .map(|read| read.map(Arc::unwrap_or_clone))
}

async fn execute_with<S: ContentScan + Clone + Send + Sync + 'static>(
    provider: &GitHubProvider,
    query: &GhGetFileContentQuery,
    request_context: &RequestContext,
    window: Option<usize>,
    shaping: Shaping<S>,
    (withholds, fallback): (&(dyn Fn(&str) -> bool + Sync), &RegexFallback),
    read_commit: &mut Option<String>,
) -> Result<Result<Arc<GhGetFileContentResult>, String>, ProviderError> {
    // Resolve the ref once, then read the body at
    // the immutable SHA.
    let sha = provider
        .resolve_reference(
            access::owner(query),
            access::repo(query),
            access::reference(query),
            request_context,
        )
        .await?;
    *read_commit = Some(sha.clone());
    let content_request = ContentRequest {
        owner: access::owner(query).to_owned(),
        repo: access::repo(query).to_owned(),
        path: access::path(query).to_owned(),
        reference: Some(sha),
    };
    let (acquired, symlink_target) = match provider
        .get_file_bytes_following_links(&content_request, request_context, withholds)
        .await?
    {
        Ok(read) => read,
        Err(target) => return Ok(Err(target)),
    };
    // The one text rule localFetch reads by: binary is refused here, once.
    crate::gh_shared::text::admit_read(&acquired)?;
    // A renamed repository: later requests and every lead use the canonical
    // name (a redirect-free read of a never-redirected name costs nothing).
    let (renamed_warning, canonical) = crate::gh_shared::canonical_query(
        provider,
        query,
        access::owner(query),
        access::repo(query),
        request_context,
    )
    .await?
    .unzip();
    let query = canonical.as_ref().unwrap_or(query);
    let fetched = Fetched {
        window,
        renamed_warning,
        symlink_target,
        fallback: fallback.clone(),
    };
    // Plain and ranked reads both decode, scan and shape source text. Keep
    // that synchronous work off the async worker that serves other requests.
    let worker_query = query.clone();
    let result = tokio::task::spawn_blocking(octocode_io::notice::carried(move || {
        let kept = shaped_key(&worker_query, &acquired, &fetched, &shaping.security);
        let weight = acquired
            .bytes
            .len()
            .saturating_mul(2)
            .max(std::mem::size_of::<GhGetFileContentResult>());
        let prepare = || {
            shape(
                &worker_query,
                acquired,
                fetched,
                &shaping.security,
                &shaping.context,
            )
            .map(Arc::new)
        };
        let Some((key, policy)) = kept else {
            return prepare();
        };
        let stopped = || shaping.context.check().is_err();
        SHAPED.get_or_compute(key, &policy, &stopped, || {
            let value = prepare();
            // Never keep a failed, interrupted or deadline-limited read.
            let keep = value.as_ref().ok().and_then(|result| {
                let read = &result.file.content;
                (read.status != octocode_tools_shared::source_view::ReadStatus::Error
                    && read.error_code.is_none()
                    && read.error.is_none()
                    && read.is_partial != Some(true)
                    && !stopped())
                .then_some(weight)
            });
            Computed { value, keep }
        })
    }))
    .await
    .map_err(|_| {
        ProviderError::new(
            octocode_github::ProviderErrorKind::Decode,
            "content worker failed",
        )
    })??;
    // When the file last changed is its history, one documented call away
    // (ghSearchHistory), never a lead of every read. Its kind follows from
    // its path, which the request states.
    Ok(Ok(result))
}

/// Reads as shaped, by everything shaping reads: the bytes (by digest), the
/// commit they were read at, the query, the response window and the
/// read's notes, under the scanner's limits. A repeated read of the same file
/// (a saved answer served it) is answered as shaped before, not scanned and
/// cut again. Only the process's own scanner's work is kept, and never a
/// ranked read (its judge answers may differ).
static SHAPED: PageMemo<Result<Arc<GhGetFileContentResult>, ProviderError>> = PageMemo::reusable();

/// The [`SHAPED`] key and policy of this read; `None` when it is not kept.
fn shaped_key(
    query: &GhGetFileContentQuery,
    acquired: &octocode_github::ContentResponse,
    fetched: &shape::Fetched,
    security: &impl ContentScan,
) -> Option<(String, String)> {
    let scanner = security.kept()?;
    // The transport can return the same file alone or inside different
    // GraphQL batches. Neither the envelope length nor an asserted blob
    // identifier proves which bytes the scanner actually judged. Frame the
    // bytes before the selector and keep no raw query terms in the key.
    let mut hash = octocode_engine::digest::HashWriter::default();
    hash.update(acquired.bytes.len().to_le_bytes());
    hash.update(&acquired.bytes);
    let fallback = match &fetched.fallback {
        RegexFallback::Off => ("off", None),
        RegexFallback::Allowed => ("allowed", None),
        RegexFallback::Read(entries) => ("read", Some(entries.as_ref())),
    };
    serde_json::to_writer(
        &mut hash,
        &(
            &acquired.resolved_ref,
            query,
            fetched.window,
            &fetched.renamed_warning,
            &fetched.symlink_target,
            fallback,
        ),
    )
    .ok()?;
    let key = hex::encode(hash.finalize());
    Some((key, format!("{:?}", scanner.limits())))
}

/// This tool's recovery for the shared response stages.
pub struct Output;
impl octocode_runtime_base::response::output::ToolOutput for Output {
    fn error_hint(&self, code: ErrorCode, _query: &serde_json::Value) -> Option<&'static str> {
        // The message names the item; `repair` is the corrected read. A
        // symbols read no outline can serve is not an error here: the shared
        // reader serves the content and says so (`viewFallback`).
        // A minified file's message names its own route (matchString): the
        // shared hint names local tools, which cannot read this file.
        matches!(
            code,
            ErrorCode::InvalidPattern
                | ErrorCode::LanguageUnsupported
                | ErrorCode::LargeSourceWindowOnly
        )
        .then_some(octocode_runtime_base::response::output::NO_HINT)
    }
}

#[cfg(test)]
pub mod tests;
