//! ghStructure: a known repository's tree at one commit, optionally written
//! to a local directory (`materialize`).
use crate::gh_git::blobs::BlobSource;
use crate::gh_shared::{
    GhFailure, PathRecovery, RepoPath, WarmTarget, default_branch, locate_path, missing_path,
    push_warning_front, read_failure_scope, search_failure, with_read_recovery,
};
use octocode_contract_types::{
    GhStructureQuery, GhStructureQueryLanguages, GhStructureQueryRefs, GhStructureQueryTree,
};
use octocode_github::{
    ContentsEntry, GitHubProvider, ProviderError, ProviderErrorKind, ProviderErrorReason,
    RequestContext, TreeRequest,
};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::ToolData;
use octocode_runtime_base::response::result::query_row;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::Path;

mod failures;
mod listing;
pub mod materialize;
mod refs;
mod tag_order;
mod traverse;
mod tree;
use failures::*;
use listing::*;
use materialize::*;
use traverse::*;
use tree::*;

/// The ref `query` resolves before walking its tree: a first-page tree
/// listing whose ref is not already a full commit SHA.
pub fn warm_target(query: &Value) -> Option<WarmTarget> {
    let GhStructureQuery::Tree(tree) =
        <GhStructureQuery as serde::Deserialize>::deserialize(query).ok()?
    else {
        return None;
    };
    if tree.walk_offset.is_some() || tree.materialize_offset.is_some() {
        return None;
    }
    let target = WarmTarget {
        owner: tree.owner.to_string(),
        repo: tree.repo.to_string(),
        reference: tree.ref_.as_ref().map(|r| r.as_str().to_owned()),
        path: String::new(),
    };
    target.resolves().then_some(target)
}

/// Run one ghStructure row. `window`: the response chars the row's page may
/// fill (its share of the response page), `None` for the fallback window;
/// a page continues by its row offset, so any window reads it.
pub async fn run(
    provider: &GitHubProvider,
    query: &GhStructureQuery,
    request: Result<&RequestContext, ProviderError>,
    home: &Path,
    blobs: Option<&BlobSource>,
    window: Option<usize>,
) -> Result<ToolData, GhFailure> {
    if let GhStructureQuery::Tree(query) = query {
        return run_tree(provider, query, request, home, blobs, window).await;
    }
    let context = request.map_err(search_failure)?;
    let error = match execute_within(provider, query, context, home, blobs, window).await {
        Ok(output) => return Ok(output),
        Err(error) => error,
    };
    let (owner, repo) = repository(query);
    let renamed = crate::gh_shared::canonical_query(provider, query, owner, repo, context)
        .await
        .ok()
        .flatten();
    let query = renamed.as_ref().map_or(query, |(_, canonical)| canonical);
    let (owner, repo) = repository(query);
    Err(with_read_recovery(
        provider,
        search_failure(error),
        ToolId::GhStructure,
        query,
        owner,
        repo,
        context,
    )
    .await)
}

fn repository(query: &GhStructureQuery) -> (&str, &str) {
    match query {
        GhStructureQuery::Tree(query) => (query.owner.as_str(), query.repo.as_str()),
        GhStructureQuery::Refs(query) => (query.owner.as_str(), query.repo.as_str()),
        GhStructureQuery::Languages(query) => (query.owner.as_str(), query.repo.as_str()),
    }
}

/// [`execute_within`] the fallback window.
#[cfg(test)]
pub(crate) async fn execute(
    provider: &GitHubProvider,
    query: &GhStructureQuery,
    context: &RequestContext,
    home: &Path,
    blobs: Option<&BlobSource>,
) -> Result<ToolData, ProviderError> {
    execute_within(provider, query, context, home, blobs, None).await
}

/// One row whose page fills `window` response chars ([`run`]).
pub(crate) async fn execute_within(
    provider: &GitHubProvider,
    query: &GhStructureQuery,
    context: &RequestContext,
    home: &Path,
    blobs: Option<&BlobSource>,
    window: Option<usize>,
) -> Result<ToolData, ProviderError> {
    match query {
        GhStructureQuery::Tree(query) => {
            execute_tree(provider, query, context, home, blobs, (&mut None, window)).await
        }
        GhStructureQuery::Refs(query) => refs::refs(provider, query, context, window).await,
        GhStructureQuery::Languages(query) => refs::languages(provider, query, context).await,
    }
}

/// Run one ghStructure row. A listing of a missing path names the path and
/// lists the nearest existing directory (case-corrected) with
/// `hints.viewTree`; without a located directory it lists the parent.
async fn run_tree(
    provider: &GitHubProvider,
    query: &GhStructureQueryTree,
    request: Result<&RequestContext, ProviderError>,
    home: &Path,
    blobs: Option<&BlobSource>,
    window: Option<usize>,
) -> Result<ToolData, GhFailure> {
    let context = request.map_err(search_failure)?;
    let listed = listed_at(query).map_err(search_failure)?;
    let query = listed.as_ref().unwrap_or(query);
    let mut read_commit = None;
    let read = execute_tree(
        provider,
        query,
        context,
        home,
        blobs,
        (&mut read_commit, window),
    );
    let error = match read.await {
        Ok(output) => return Ok(output),
        Err(error) => error,
    };
    let error = classify_unresolved_sha(provider, query, context, error).await;
    let path = query
        .path
        .as_deref()
        .map_or("", String::as_str)
        .trim_matches('/');
    let requested = query.ref_.as_ref().map(|value| value.as_str());
    // A path failure comes after its ref resolved: its leads pin that commit,
    // and name a renamed repository as it is now.
    let scope = read_failure_scope(
        provider,
        query.owner.as_str(),
        query.repo.as_str(),
        path,
        read_commit,
        error,
        context,
    )
    .await;
    let error = scope.error;
    let renamed = scope
        .canonical
        .as_ref()
        .and_then(|(owner, repo)| crate::gh_shared::with_repo(query, owner, repo).ok());
    let query = renamed.as_ref().unwrap_or(query);
    let at = RepoPath {
        owner: query.owner.as_str(),
        repo: query.repo.as_str(),
        path,
        reference: scope.commit.as_deref().or(requested),
    };
    if error.reason == Some(ProviderErrorReason::PathIsFile) {
        return Err(file_failure(error, &at));
    }
    if error.reason == Some(ProviderErrorReason::Submodule) {
        let failure = search_failure(error);
        return Err(crate::gh_shared::submodule_failure(provider, &at, context, failure).await);
    }
    if !missing_path(&error, Some(at.path)) {
        return Err(with_read_recovery(
            provider,
            search_failure(error),
            ToolId::GhStructure,
            query,
            at.owner,
            at.repo,
            context,
        )
        .await);
    }
    let found = locate_path(provider, &at, context).await;
    // One folder differs from the path only in case: it is listed, at the
    // commit the failed listing resolved, and the page says so.
    if let Some(path) = found
        .as_ref()
        .filter(|found| found.file.is_none() && renamed.is_none())
        .map(|found| found.directory.as_str())
        .filter(|path| *path != at.path && path.eq_ignore_ascii_case(at.path))
        && let Ok(query) = octocode_runtime_base::response::result::edited_query(
            query,
            &serde_json::json!({"path": path, "ref": at.reference}),
        )
    {
        let said = crate::gh_shared::failure::read_in_its_case(at.path, path);
        return match execute_tree(provider, &query, context, home, blobs, (&mut None, window)).await
        {
            Ok(mut page) => {
                octocode_runtime_base::response::paging::push_warnings(&mut page.data, [said]);
                Ok(page)
            }
            Err(error) => {
                let failure = if missing_path(&error, Some(path)) {
                    path_failure(error, &RepoPath { path, ..at }, requested, found.as_ref())
                } else {
                    search_failure(error)
                };
                Err(at.failed_correction(path, requested, failure))
            }
        };
    }
    Err(path_failure(error, &at, requested, found.as_ref()))
}

/// The query with its `path` as the repository names it
/// ([`crate::gh_shared::listing_path`]), so the listing, its
/// continuations and its recovery leads all name one path; `None` when it
/// already does. A path climbing above the root is invalid input.
fn listed_at(query: &GhStructureQueryTree) -> Result<Option<GhStructureQueryTree>, ProviderError> {
    let Some(requested) = query.path.as_deref().map(String::as_str) else {
        return Ok(None);
    };
    let path = crate::gh_shared::listing_path(requested)?;
    if path == requested {
        return Ok(None);
    }
    let path = path
        .parse()
        .map_err(|error: octocode_contract_types::error::ConversionError| {
            ProviderError::new(ProviderErrorKind::Validation, error.to_string())
        })?;
    Ok(Some(GhStructureQueryTree {
        path: Some(path),
        ..query.clone()
    }))
}

use crate::gh_shared::CONTENTS_LIMIT;
/// GitHub reads one listing step (a walk level, a materialize chunk) sends at
/// once: the request budget's own concurrency, so a step keeps every permit
/// busy and no read waits on a permit the step itself holds.
fn read_concurrency(provider: &GitHubProvider) -> usize {
    provider.transport.read_concurrency()
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct TreeEntry {
    path: String,
    kind: EntryKind,
    size: Option<u64>,
    /// The git blob id of a file at the listed commit. A materialize
    /// fetches these through git; a listing that did not name one
    /// (`None`, as in a saved older one) reads the file over REST.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oid: Option<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
enum EntryKind {
    File,
    Dir,
    /// A repository symlink: listed with its target path, never read as a
    /// file.
    Link,
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Traversal {
    entries: Vec<TreeEntry>,
    failed_subtrees: usize,
    contents_limit: bool,
    /// What the listing does not show, by kind (`submodule`): the
    /// repository-relative paths of entries with no listable content, each
    /// kind stated once beside its paths. Every
    /// committed directory is listed and walked: a tree holds only tracked
    /// content, so the local build-output prune names (`build/`,
    /// `coverage/`, `node_modules/`) do not apply to it.
    #[serde(default)]
    omitted: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    /// Entries a Contents listing types `file` that no git tree typed, left
    /// out: a link to a file is typed `file` there, and a contents read of
    /// it answers the target's bytes under the link's name.
    #[serde(default)]
    unchecked: usize,
    /// Entries below `maxDepth` of the subtrees read whole: never listed,
    /// only counted under the listed folder above them ([`folder_counts`]).
    #[serde(default)]
    deeper: Vec<TreeEntry>,
    /// The folders (repo-relative, `""` the repository root) whose whole
    /// subtree the walk read: a folder in one has a known count.
    #[serde(default)]
    whole: std::collections::BTreeSet<String>,
    /// Listed entries the `exclude` globs left out.
    #[serde(default)]
    excluded: usize,
    /// Listed entries `testCode` left out.
    #[serde(default)]
    test_code_excluded: usize,
    /// Each listable folder's real count (each entry below it at every depth)
    /// as read, before the filters cut the listing: what a folder states
    /// ([`folder_counts`]) under `include`, `exclude` or `testCode`, never
    /// the matches left inside it. `None`: nothing filtered the entries.
    #[serde(skip)]
    real_counts: Option<std::collections::HashMap<String, usize>>,
}

impl Traversal {
    /// The walk left entries unlisted that the same listing may read on a
    /// retry: a folder that failed to list, or files no tree typed.
    fn missed(&self) -> bool {
        self.failed_subtrees > 0 || self.unchecked > 0
    }
}

/// What one listing covers: the requested directory, the depth, and the
/// `include` globs (ORed: a path matching any is kept), which read paths
/// relative to that directory, as the local walks read theirs; the
/// `exclude` globs, which leave a path out with all below it, as the local
/// walks prune; and the side of the test-code line `testCode` keeps, judged
/// by the repository path alone ([`octocode_engine::text::test_paths::is_test_path`]),
/// as structureSearch judges a path it reads no mount or item of.
struct Scope {
    path: String,
    depth: usize,
    filter: Option<crate::include_globs::IncludeGlobs>,
    path_regex: octocode_engine::search::path_regex::PathRegex,
    exclude: Option<ExcludeGlobs>,
    test_code: Option<octocode_contract_types::TestCode>,
}

/// `exclude` globs over paths below the listed directory, compiled by the
/// local walks' own code ([`octocode_engine::search::glob::compile`], where
/// `!x` means the same as `x`) against a base no repository path names, so
/// no file system is read.
struct ExcludeGlobs(octocode_engine::search::glob::Globs);

impl ExcludeGlobs {
    const BASE: &str = "/octocode-exclude-base";

    fn new<'a>(globs: impl IntoIterator<Item = &'a str>) -> Result<Self, ProviderError> {
        let globs = globs.into_iter().map(str::to_owned).collect::<Vec<_>>();
        octocode_engine::search::glob::compile(Path::new(Self::BASE), &[], &globs)
            .map(Self)
            .map_err(|error| ProviderError::new(ProviderErrorKind::Validation, error.to_string()))
    }

    /// Whether a glob matches `relative` (a `/`-separated path below the base).
    fn matches(&self, relative: &str, is_dir: bool) -> bool {
        self.0
            .excludes(&Path::new(Self::BASE).join(relative), is_dir)
    }
}

impl Scope {
    /// The listed entries of the walk: those the `include` globs keep
    /// (matched against paths relative to the listed directory), directory by
    /// directory in path order, so a page of a deep listing carries each
    /// directory's files with its folders instead of every folder of the
    /// tree before the first file. An omitted entry stays named only when
    /// the globs keep its path too.
    fn select(&self, traversal: &mut Traversal) {
        let filters = self.filter.is_some()
            || !self.path_regex.is_empty()
            || self.exclude.is_some()
            || self
                .test_code
                .is_some_and(|test_code| test_code != octocode_contract_types::TestCode::Include);
        if filters {
            traversal.real_counts = Some(real_counts(traversal));
            self.filter_entries(traversal);
        }
        fn parent(path: &str) -> &str {
            path.rsplit_once('/').map_or("", |(dir, _)| dir)
        }
        traversal.entries.sort_by(|left, right| {
            parent(&left.path)
                .cmp(parent(&right.path))
                .then_with(|| left.path.cmp(&right.path))
        });
    }

    /// The folders of the walk at the listing's depth, whose contents the walk
    /// did not list: those no `exclude` prunes and no `testCode` side drops,
    /// and an `include` keeps or can reach below. Read before [`Self::select`]
    /// drops the folders an `include` glob does not name.
    fn boundary_folders(&self, entries: &[TreeEntry]) -> Vec<String> {
        entries
            .iter()
            .filter(|entry| {
                entry.kind == EntryKind::Dir
                    && relative(&entry.path, &self.path).split('/').count() >= self.depth
                    && !self.pruned(&entry.path, true)
                    && self.on_kept_side(&entry.path, true)
                    && self.filter.as_ref().is_none_or(|filter| {
                        let below = self.below(&entry.path);
                        filter.matches(below, true) || filter.reaches(below)
                    })
            })
            .map(|entry| entry.path.clone())
            .collect()
    }

    /// Earlier windows only contribute to totals and offsets. Apply the same
    /// filters without sorting or computing folder counts for those windows.
    fn filter_entries(&self, traversal: &mut Traversal) {
        // These are only for folder counts. The current window already
        // recorded them before filtering; earlier windows never show them.
        traversal.deeper = Vec::new();
        if self.filter.is_some() || !self.path_regex.is_empty() {
            let kept = |path: &str, is_dir: bool| self.included(path, is_dir);
            traversal
                .entries
                .retain(|entry| kept(&entry.path, entry.kind == EntryKind::Dir));
            for paths in traversal.omitted.values_mut() {
                paths.retain(|path| kept(path, false));
            }
            traversal.omitted.retain(|_, paths| !paths.is_empty());
        }
        let listed = traversal.entries.len();
        let unpruned = |entry: &TreeEntry| !self.pruned(&entry.path, entry.kind == EntryKind::Dir);
        traversal.entries.retain(unpruned);
        for paths in traversal.omitted.values_mut() {
            paths.retain(|path| !self.pruned(path, false) && self.on_kept_side(path, false));
        }
        traversal.omitted.retain(|_, paths| !paths.is_empty());
        traversal.excluded = listed - traversal.entries.len();
        let listed = traversal.entries.len();
        let on_side =
            |entry: &TreeEntry| self.on_kept_side(&entry.path, entry.kind == EntryKind::Dir);
        traversal.entries.retain(on_side);
        traversal.test_code_excluded = listed - traversal.entries.len();
    }

    /// Keep entries below the listed base. Regex misses never prune descent.
    fn included(&self, path: &str, is_dir: bool) -> bool {
        let below = self.below(path);
        self.filter
            .as_ref()
            .is_none_or(|filter| filter.matches(below, is_dir))
            && self.path_regex.matches(below)
    }

    /// Whether the listing keeps `entry`, as [`Self::select`] judges it: the
    /// `include` globs keep it, no `exclude` glob prunes it, and `testCode`
    /// keeps its side.
    fn keeps(&self, entry: &TreeEntry) -> bool {
        let is_dir = entry.kind == EntryKind::Dir;
        self.included(&entry.path, is_dir)
            && !self.pruned(&entry.path, is_dir)
            && self.on_kept_side(&entry.path, is_dir)
    }

    /// Whether an `exclude` glob matches `path` (repo-relative) or a folder
    /// above it below the listed directory: a matched folder is left out
    /// with everything it holds, as a local walk prunes it.
    fn pruned(&self, path: &str, is_dir: bool) -> bool {
        let Some(exclude) = &self.exclude else {
            return false;
        };
        let below = self.below(path);
        exclude.matches(below, is_dir)
            || below.match_indices('/').any(|(at, _)| {
                below
                    .get(..at)
                    .is_some_and(|above| exclude.matches(above, true))
            })
    }

    /// Whether `testCode` keeps the entry at `path` (repo-relative): a
    /// folder by its path as a folder, a file (or link) by its path.
    /// Nothing prunes: a production folder may hold a test file.
    fn on_kept_side(&self, path: &str, is_dir: bool) -> bool {
        use octocode_contract_types::TestCode;
        let test = || {
            if is_dir {
                octocode_engine::text::test_paths::is_test_path(&format!("{path}/"))
            } else {
                octocode_engine::text::test_paths::is_test_path(path)
            }
        };
        match self.test_code {
            None | Some(TestCode::Include) => true,
            Some(TestCode::Exclude) => !test(),
            Some(TestCode::Only) => test(),
        }
    }

    /// `path` (repo-relative) as the globs read it: below the listed
    /// directory.
    fn below<'a>(&self, path: &'a str) -> &'a str {
        if self.path.is_empty() {
            return path;
        }
        path.strip_prefix(self.path.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(path)
    }

    fn of(query: &GhStructureQueryTree) -> Result<Self, ProviderError> {
        let path_regex = octocode_engine::search::path_regex::PathRegex::compile(
            query.path_regex.as_deref().map(String::as_str),
        )
        .map_err(|error| ProviderError::new(ProviderErrorKind::Validation, error.to_string()))?;
        let filter = if query.include.is_empty() {
            None
        } else {
            Some(
                crate::include_globs::IncludeGlobs::new(
                    query.include.iter().map(|glob| glob.as_str()),
                )
                .map_err(|error| {
                    ProviderError::new(ProviderErrorKind::Validation, error.to_string())
                })?,
            )
        };
        let exclude = if query.exclude.is_empty() {
            None
        } else {
            Some(ExcludeGlobs::new(
                query.exclude.iter().map(|glob| glob.as_str()),
            )?)
        };
        let path =
            crate::gh_shared::listing_path(query.path.as_deref().map_or("", String::as_str))?;
        // A name search, a materialize and a size rank take every level unless
        // the caller bounds them: each selects files, and a folder is not one.
        let depth = match query.max_depth {
            Some(depth) => octocode_engine::num::saturating_usize(depth.get()),
            None if filter.is_some()
                || !path_regex.is_empty()
                || query.materialize == Some(true)
                || ranks_by_size(query) =>
            {
                max_listing_depth()
            }
            None => 1,
        };
        Ok(Self {
            path,
            depth,
            filter,
            path_regex,
            exclude,
            test_code: query.test_code,
        })
    }
}

#[cfg(test)]
mod tests;

/// This tool's recovery for the shared response stages.
pub struct Output;
impl octocode_runtime_base::response::output::ToolOutput for Output {}
