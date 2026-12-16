//! `include` on a comparison's commits: a commit page keeps the commits
//! that change a path the globs match. Each commit is decided by its own
//! changed files, as a commit read lists them (a merge's against its first
//! parent), so the kept set is what reading each commit with the same
//! `include` shows; never a date window or a path history, whose merge
//! simplification can hide a commit that touched the path.
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::filter::FileScope;
use crate::gh_get_history_item::pr_menu::{base_public_query, remove_key};
use crate::gh_get_history_item::pr_sections::COMMIT_DETAIL_CONCURRENCY;
use crate::gh_get_history_item::util::str_at;
use crate::gh_get_history_item::window::{
    COMMIT_FILE_BATCH, MAX_COMMIT_FILE_BATCHES, WindowSpec, commit_file_items, load_window_with,
};
use crate::gh_get_history_item::{
    HistoryItemRequest, ItemOperation, gh_get_history_item_query, validation,
};
use futures_util::{StreamExt as _, TryStreamExt as _};
use octocode_github::{ProviderError, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::Continuation;
use serde_json::{Value, json};

/// What `include` left of one commit page.
#[derive(Clone, Copy, Debug)]
pub(super) struct Touching {
    /// The page's commits before the scope.
    pub(super) listed: usize,
    /// Commits kept: each changes a matching path, or lists more files than
    /// GitHub serves with no match among those served ([`Self::unproven`]).
    pub(super) kept: usize,
    /// Kept commits whose file list stops at GitHub's limit with no match
    /// read: the files past it are unread, so they are kept, not dropped.
    pub(super) unproven: usize,
}

impl Touching {
    /// The page's commits that change no matching path.
    pub(super) fn left_out(self) -> usize {
        self.listed.saturating_sub(self.kept)
    }

    /// What the row says of the scope: how many commits it kept of how many
    /// the page listed (`on this page` when the range has other pages), and
    /// the kept commits whose files GitHub's limit cut before a match.
    pub(super) fn warnings(self, paged: bool) -> Vec<String> {
        let mut said = Vec::new();
        if self.left_out() > 0 {
            let scope = if paged { " on this page" } else { "" };
            said.push(format!(
                "include kept {} of {} commits{scope}: the others change no matching path; related[] lists them all.",
                self.kept, self.listed
            ));
        }
        if self.unproven > 0 {
            said.push(format!(
                "{} kept commits list more than {} changed files, GitHub's limit: none of those listed matches include, and the rest are unread.",
                self.unproven,
                MAX_COMMIT_FILE_BATCHES * COMMIT_FILE_BATCH
            ));
        }
        said
    }
}

/// Keep, in `raw["commits"]`, the commits that change a path `include`
/// matches; `None` when the read names no `include`.
pub(super) async fn keep_touching(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    raw: &mut Value,
    context: &RequestContext,
) -> Result<Option<Touching>, ProviderError> {
    let include = gh_get_history_item_query::include_patterns(query);
    if include.is_empty() {
        return Ok(None);
    }
    let scope = FileScope {
        paths: Some(crate::include_globs::IncludeGlobs::new(include).map_err(|m| validation(&m))?),
        status: Vec::new(),
    };
    let commits = match raw.get_mut("commits").map(Value::take) {
        Some(Value::Array(commits)) => commits,
        _ => Vec::new(),
    };
    let scope = &scope;
    let verdicts: Vec<Verdict> = futures_util::stream::iter(&commits)
        .map(|commit| async move {
            let sha = str_at(commit, "/sha").unwrap_or_default();
            touches(source, query, sha, scope, context).await
        })
        .buffered(COMMIT_DETAIL_CONCURRENCY)
        .try_collect()
        .await?;
    let listed = commits.len();
    let unproven = verdicts.iter().filter(|v| **v == Verdict::Unproven).count();
    let kept = commits
        .into_iter()
        .zip(verdicts)
        .filter(|(_, verdict)| *verdict != Verdict::Untouched)
        .map(|(commit, _)| commit)
        .collect::<Vec<_>>();
    let touching = Touching {
        listed,
        kept: kept.len(),
        unproven,
    };
    raw["commits"] = Value::Array(kept);
    Ok(Some(touching))
}

/// Whether one commit changes a path in `scope`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Touches,
    Untouched,
    /// No served file matches, and GitHub's file limit cut the list.
    Unproven,
}

/// One commit's verdict from its changed files, read until the first match
/// (the same batches a commit read loads).
async fn touches(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    sha: &str,
    scope: &FileScope,
    context: &RequestContext,
) -> Result<Verdict, ProviderError> {
    let mut loaded = load_window_with(
        source,
        &[
            "repos",
            gh_get_history_item_query::owner(query),
            gh_get_history_item_query::repo(query),
            "commits",
            sha,
        ],
        WindowSpec {
            batch_size: COMMIT_FILE_BATCH,
            max_batches: MAX_COMMIT_FILE_BATCHES,
            page: 1,
            page_size: 1,
            filtered: true,
            provider_total: None,
            prefetched: None,
        },
        |file| scope.matches(file),
        commit_file_items,
        context,
    )
    .await?;
    loaded.mark_commit_file_limit();
    Ok(if loaded.items.iter().any(|file| scope.matches(file)) {
        Verdict::Touches
    } else if loaded.state.capped {
        Verdict::Unproven
    } else {
        Verdict::Untouched
    })
}

/// The commits the scope left out stay reachable: the same commit page of
/// the pinned comparison (`pinned`) without `include`. The row's warning
/// points at it, so it is a call the row needs.
pub(super) fn without_include(pinned: &HistoryItemRequest) -> Value {
    let mut same = base_public_query(pinned, ItemOperation::Compare);
    for key in ["include", "fileStatus", "offset"] {
        remove_key(&mut same, key);
    }
    same["sections"] = json!(["commits"]);
    Continuation::related(ToolId::GhGetHistoryItem, same)
        .required()
        .build()
}
