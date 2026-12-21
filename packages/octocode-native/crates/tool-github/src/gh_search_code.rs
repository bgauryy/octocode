//! ghSearchCode: indexed default-branch code or path search.
mod code_output;
mod cut;
mod empty;
mod filters;
mod fragments;
mod leads;
mod lines;
mod listed;
mod page_facts;
mod part;
#[cfg(test)]
mod provider_tests;
mod query;
mod ranking;
mod repo_commits;
mod search_page;
mod spelled;

use crate::gh_shared::{
    GhFailure, Rerun, SearchWindow, add_next, field_names, pick_rows, rerun_renamed,
    search_failure, search_may_be_renamed, with_ref_recovery, with_search_repair,
};
use octocode_engine::num::saturating_usize;
use octocode_github::{GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::ToolData;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::json;

use octocode_contract_types::{GhSearchCodeQuery, GhSearchCodeQueryMatchInItem};

#[cfg(any(test, feature = "test-support"))]
pub(crate) use page_facts::INDEX_RETURNED_NOTHING;
#[cfg(test)]
use page_facts::index_max_file_bytes;
use page_facts::{
    add_reads, disclose_completeness, disclose_coverage, disclose_incomplete, disclose_reads,
    pagination, skeleton, walked,
};
use query::Ask;
use search_page::search_page;

/// Whether the path policy withholds a repository file under the current
/// settings ([`octocode_runtime_base::policy::path::PathPolicy::withholds_repository_file`]):
/// such a row lists its path only, with no line read or fragment.
pub(crate) type Withholds<'a> = &'a (dyn Fn(&str) -> bool + Sync);

/// A likely file can answer the entire row at its pinned commit. Delay
/// index-only lookups until we know the probe needed an indexed fallback.
fn defer_index(query: &GhSearchCodeQuery) -> bool {
    query
        .path
        .as_deref()
        .is_some_and(|path| code_output::file_scope(path).is_some())
}

/// Refs resolved before scanning hits: the pinned ref and, for a likely
/// index read, the default-branch head.
pub fn warm_targets(query: &serde_json::Value) -> Vec<crate::gh_shared::WarmTarget> {
    let Ok(query) = <GhSearchCodeQuery as serde::Deserialize>::deserialize(query) else {
        return Vec::new();
    };
    let (Some(repo), Some(reference)) = (query.repo.as_ref(), code_output::requested_ref(&query))
    else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    let pinned = crate::gh_shared::WarmTarget {
        owner: query.owner.to_string(),
        repo: repo.to_string(),
        reference: Some(reference.to_owned()),
        path: String::new(),
    };
    if pinned.resolves() {
        targets.push(pinned);
    }
    if query.index_head.is_none() && !defer_index(&query) {
        targets.push(crate::gh_shared::WarmTarget {
            owner: query.owner.to_string(),
            repo: repo.to_string(),
            reference: None,
            path: String::new(),
        });
    }
    targets
}

/// Repository metadata `query` reads unconditionally (`default_branch` and
/// `archived` when pinned to a `ref`).
pub fn warm_repository(query: &serde_json::Value) -> Option<(String, String)> {
    let query = <GhSearchCodeQuery as serde::Deserialize>::deserialize(query).ok()?;
    let repo = query.repo.as_ref()?;
    code_output::requested_ref(&query)?;
    (!defer_index(&query)).then(|| (query.owner.to_string(), repo.to_string()))
}

/// Run one ghSearchCode row. `window` is the row's share of the response
/// page: a page reads the files of the rows it holds ([`part`]); `None`
/// reads every row of the page.
pub async fn run(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    request: Result<&RequestContext, ProviderError>,
    security: &(impl ContentScan + Sync),
    withholds: Withholds<'_>,
    window: Option<usize>,
) -> Result<ToolData, GhFailure> {
    let context = request.as_ref().ok().copied();
    let result = match request {
        Ok(context) => execute_within(provider, query, context, security, withholds, window).await,
        Err(error) => Err(error),
    };
    let error = match result {
        Ok(data) => return Ok(data),
        Err(error) => error,
    };
    // A page past the 1,000-result window repairs to the search's last real
    // page: the window's last page, or the first page's own last page when
    // it names an earlier one (one search). Its reachable
    // results are the first page's total (every merged search's).
    let window = match context {
        Some(context)
            if error.reason == Some(octocode_github::ProviderErrorReason::SearchWindowExceeded) =>
        {
            let window_last = SearchWindow::PageEnd.last_page(per_search(
                limit(query),
                query::scopes(query, Ask::First).len(),
            ));
            let first = search_page(provider, query, 1, limit(query), context, withholds, None)
                .await
                .ok();
            let last = first
                .as_ref()
                .map_or(window_last, |page| page.pages.max(1).min(window_last));
            Some((last, first.map(|page| page.total)))
        }
        _ => None,
    };
    // Sent without a credential: what GitHub refuses is the missing token.
    let no_token =
        context.is_some_and(|context| crate::gh_shared::failure::lacks_token(&error, context));
    Err({
        let repo = query.repo.as_deref().map(std::string::String::as_str);
        let mut failure = with_search_repair(
            search_failure(error),
            ToolId::GhSearchCode,
            query,
            limit(query),
            Some(&query.owner),
            repo,
        );
        if failure.error.kind == octocode_github::ProviderErrorKind::RateLimited {
            failure = with_file_read(failure, query, withholds);
        }
        if no_token {
            failure = without_token(failure, query);
        }
        if let Some((last, reachable)) = window {
            // Stated in the query's `limit`: each merged search's own page
            // size is internal.
            failure.message = format!(
                "Page {} is past GitHub's search window: at limit {}, page {last} is the last{}.",
                saturating_usize(query.page.get()),
                limit(query),
                reachable.map_or_else(String::new, |total| format!(
                    ", reaching the first {total} results"
                )),
            );
            if let Some(row) = failure
                .calls
                .as_mut()
                .and_then(|next| next.pointer_mut("/repair/input/queries/0"))
            {
                row["page"] = json!(last);
            }
        }
        match (repo, context) {
            // A scoped search of a repository that did not resolve names
            // the owner when no such login exists, as every read does.
            (Some(repo), Some(context)) => {
                crate::gh_shared::failed_read::name_missing_owner(
                    provider,
                    with_ref_recovery(failure, &query.owner, repo),
                    &query.owner,
                    context,
                )
                .await
            }
            (Some(repo), None) => with_ref_recovery(failure, &query.owner, repo),
            // An owner-wide search that found no such login: the message
            // names the login, and its one hint is the spelling.
            (None, _)
                if failure.error.reason
                    == Some(octocode_github::ProviderErrorReason::UserNotFound) =>
            {
                GhFailure {
                    message: crate::gh_shared::owner_not_found_message(&query.owner),
                    ..failure
                }
                .hint(crate::gh_shared::OWNER_SPELLING_HINT)
            }
            (None, _) => failure,
        }
    })
}

/// The row of a search GitHub refused because the call had no token. The
/// reply's `warnings` already tell the user how to add one (the credential
/// resolver says it on every anonymous call), so the row says only what that
/// warning cannot: the call that reaches the same files without a token, with
/// its next step ([`leads::without_token`]), or that naming a `repo` would
/// offer one.
fn without_token(mut failure: GhFailure, query: &GhSearchCodeQuery) -> GhFailure {
    failure.message = "GitHub code search needs a token; this call ran without one.".to_owned();
    failure.calls = leads::without_token(query).map(Box::new);
    failure.hints = if failure.calls.is_some() {
        Vec::new()
    } else {
        vec![WITHOUT_TOKEN_OWNER_HINT.to_owned()]
    };
    failure
}

/// An owner-wide search refused for want of a token names no repository to
/// reach another way, and a server may have no other way to one.
const WITHOUT_TOKEN_OWNER_HINT: &str = "Name one `repo`: the reply then offers a call that reads a public one without a token, if this server has one.";

/// A search the code-search quota refused whose `path` names one file (its
/// scope passes [`code_output::file_scope`]) also leads to reading that file for the same
/// terms: a file read spends none of the code-search quota. The search ran
/// only because the read before it could not type the path
/// ([`search_page::search_page`]: a file over the scan bound, a failed read,
/// a path missing at a requested ref); a path the policy withholds is never
/// offered, since its read is refused.
fn with_file_read(
    mut failure: GhFailure,
    query: &GhSearchCodeQuery,
    withholds: Withholds<'_>,
) -> GhFailure {
    let Some(file) = query
        .path
        .as_deref()
        .and_then(|path| code_output::file_scope(path))
    else {
        return failure;
    };
    if withholds(file.path) {
        return failure;
    }
    // Use the same ref, alternatives and case rules as an empty file search.
    let Some(read) = leads::file_scope_read(query, file.path) else {
        return failure;
    };
    let mut calls = failure
        .calls
        .take()
        .map_or_else(|| json!({}), |calls| *calls);
    calls["readFile"] = read;
    failure.calls = Some(Box::new(calls));
    failure
}

/// A `ref` that did not resolve, named as what it was looked up as (GitHub
/// answers "No commit found for SHA" for a branch name too), as
/// ghGetFileContent and ghStructure name it.
fn missing_ref(error: &ProviderError, owner: &str, repo: &str, reference: &str) -> ProviderError {
    let mut missing = ProviderError::new(
        octocode_github::ProviderErrorKind::NotFound,
        format!("Branch, tag, or SHA not found for {owner}/{repo}: \"{reference}\""),
    )
    .with_reason(octocode_github::ProviderErrorReason::RefNotFound);
    missing.status = error.status;
    missing
}

/// Files per merged page: the query's `limit`, its contract default when
/// omitted.
fn limit(query: &GhSearchCodeQuery) -> usize {
    saturating_usize(query.limit.get())
}

/// Files each merged search lists per page: each of the `k` searches a page
/// asks ([`query::scopes`]) lists `floor(per / k)` files on the same page
/// number, and the merged page holds at most `per`. A search lists at least one file, so more searches
/// than `per` merge into more than `per` files: the page then shows `per`
/// of them a part ([`execute_within`]).
fn per_search(per: usize, searches: usize) -> usize {
    (per / searches.max(1)).max(1)
}

/// [`execute_within`] with no response window: every row of the page.
#[cfg(any(test, feature = "test-support"))]
pub async fn execute(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    context: &RequestContext,
    security: &(impl ContentScan + Sync),
    withholds: Withholds<'_>,
) -> Result<ToolData, ProviderError> {
    execute_within(provider, query, context, security, withholds, None).await
}

/// One search page, or the part of it `window` holds ([`run`]). Keywords
/// that spell operators are searched as the text they are, then, when no
/// file holds it, as what they spell ([`spelled`]).
async fn execute_within(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    context: &RequestContext,
    security: &(impl ContentScan + Sync),
    withholds: Withholds<'_>,
    window: Option<usize>,
) -> Result<ToolData, ProviderError> {
    let one = |query| one_search(provider, query, context, security, withholds, window);
    let Some(spelled) = spelled::read(query) else {
        return one(query).await;
    };
    let as_text = if spelled.alone {
        None
    } else {
        let page = one(query).await?;
        // A partial search cannot establish that the literal spelling is absent.
        if page.status != Some("empty") || page.data["isPartial"] == true {
            return Ok(page);
        }
        Some(page)
    };
    match (one(&spelled.query).await, as_text) {
        (Ok(mut page), _) => {
            octocode_runtime_base::response::paging::push_warnings(
                &mut page.data,
                [spelled.warning],
            );
            Ok(page)
        }
        // The text was searched and is nowhere: that page leads to the rest.
        (Err(_), Some(page)) => Ok(page),
        (Err(error), None) => Err(error),
    }
}

/// [`execute_within`] for keywords read as they stand.
async fn one_search(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    context: &RequestContext,
    security: &(impl ContentScan + Sync),
    withholds: Withholds<'_>,
    window: Option<usize>,
) -> Result<ToolData, ProviderError> {
    // A page judges each path several times (its rows' shaping and
    // measuring, its reads and their links): the policy answers once per
    // path in this call, under the settings the call runs with.
    let judged = std::sync::Mutex::new(std::collections::HashMap::<String, bool>::new());
    let judge = |path: &str| {
        let known = judged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(path)
            .copied();
        known.unwrap_or_else(|| {
            let withheld = withholds(path);
            judged
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(path.to_owned(), withheld);
            withheld
        })
    };
    let withholds: Withholds<'_> = &judge;
    let current = saturating_usize(query.page.get());
    let per = limit(query);
    SearchWindow::PageEnd.reject(
        current,
        per_search(per, query::scopes(query, Ask::First).len()),
    )?;
    // A ref search's lines are read at the ref's commit. It resolves before
    // the index search is sent: a ref that names no branch, tag or commit
    // fails the row with no code search spent or waited for. The
    // default-branch head its index warning names resolves beside it.
    let line_commit = code_output::line_commit(provider, query, context);
    let index = code_output::index_head(provider, query, context);
    let (commit, index_head) = if defer_index(query) {
        (line_commit.await, None)
    } else {
        let (commit, head) = futures_util::future::join(line_commit, index).await;
        (commit, Some(head))
    };
    if let (Some(Err(error)), Some(repo), Some(reference)) = (
        commit.as_ref(),
        query.repo.as_deref(),
        code_output::requested_ref(query),
    ) && error.reason == Some(octocode_github::ProviderErrorReason::RefNotFound)
    {
        return Err(missing_ref(error, &query.owner, repo, reference));
    }
    let pinned = match &commit {
        Some(Ok(sha)) => Some(sha.as_str()),
        _ => None,
    };
    let data = search_page(provider, query, current, per, context, withholds, pinned).await;
    // GitHub code search does not follow renames: a scoped search a rename
    // could explain reruns once against the canonical name. The metadata
    // that check read also answers the empty page's scope check.
    let mut checked = None;
    if let Some(repo) = query.repo.as_deref()
        && search_may_be_renamed(&data, |page| {
            // A file read at its path answered it: the repository resolved.
            page.fetched == 0 && page.total == 0 && page.read.is_none()
        })
    {
        let rerun = |renamed: GhSearchCodeQuery| async move {
            Box::pin(one_search(
                provider, &renamed, context, security, withholds, window,
            ))
            .await
        };
        match rerun_renamed(provider, query, &query.owner, repo, context, rerun).await? {
            Rerun::Renamed(output) => return Ok(output),
            Rerun::Stands(metadata) => checked = metadata,
        }
    }
    let mut data = data?;
    // A page past the last holds no files of a search that has results.
    let past_end = data.fetched == 0 && data.total > 0 && current > data.pages;
    let mut items = code_output::files(&data.items, query, security)?;
    // Rows an earlier part of this page showed are ranked with the rest, so
    // the rest keeps the page's order, and listed once.
    items.retain(|row| !data.was_shown(row));
    // Recovery reads verify the requested revision, never the index's HEAD.
    let recovery_pin = pinned.filter(|_| items.is_empty()).map(str::to_owned);
    let mut value = json!({});
    let plan = code_output::plan_lines(
        provider,
        query,
        &items,
        &data.items,
        commit.clone(),
        context,
        withholds,
    )
    .await?;
    // A response holds at most `limit` files: the merged searches of more
    // extensions than `limit` list more ([`per_search`]), and the rest is
    // the next part of the same page.
    let held = items.len().min(per);
    let capped = held < items.len();
    // The page reads the files of the rows its window holds; the rest is the
    // next part of the same page.
    let (mut resolution, unshown) = match plan {
        Some(mut plan) => {
            if let Some(read) = &mut data.read {
                plan.reuse_probe(read, context, security)?;
            }
            let endpoint = provider.transport.endpoint();
            // A capped page is never shown whole: its rows have a part's room.
            let room = part::budget(window, |continues| {
                skeleton(
                    query,
                    &data,
                    (current, past_end, continues || capped),
                    endpoint,
                )
            });
            let shown = part::read(
                &mut plan,
                &items[..held],
                query,
                withholds,
                room,
                provider,
                context,
                security,
            )
            .await?;
            let unshown = items.split_off(shown.rows);
            let mut resolution = plan.resolution(0..shown.rows);
            resolution.cut(&shown.cuts, plan.window());
            (Some(resolution), unshown)
        }
        None => (None, items.split_off(held)),
    };
    let within = (!unshown.is_empty()).then(|| {
        data.listed.state_within(items.iter().filter_map(|row| {
            Some((
                row.get("owner")?.as_str()?,
                row.get("repo")?.as_str()?,
                row.get("path")?.as_str()?,
            ))
        }))
    });
    // The rest of a page is this response's own continuation
    // (`continues_page`); `pagination` counts it as files left.
    // A page the path filters thinned may have read later pages: the walk
    // resumes after the last one read.
    let more_pages = data.last < data.pages;
    let continues_page = within.is_some();
    let more = more_pages || continues_page;
    if resolution.is_none() {
        if let (Some(read), [row]) = (&data.read, items.as_mut_slice()) {
            // A successful file probe is itself the membership check at this commit.
            row["commitSha"] = json!(read.commit);
        } else {
            code_output::index_commits(&mut items, &data.items, query);
            // A page without lines still says which of its rows the ref lacks.
            resolution = code_output::verify_at_ref(
                provider, query, &items, commit, context, security, withholds,
            )
            .await?;
        }
    }
    let resolved_sha = resolution
        .as_ref()
        .and_then(|resolution| resolution.sha.clone());
    let reads = code_output::shape_files(&mut items, query, withholds, resolution);
    disclose_reads(&mut value, &reads, context);
    // Adjacent rows with identical evidence can merge. The page counts files.
    let shown_files = items.len();
    code_output::merge_identical(&mut items);
    value["files"] = serde_json::Value::Array(items);
    let fields = field_names(&query.fields);
    pick_rows(&mut value, "files", &row_id(&fields), &fields);
    repo_commits::state(&mut value);
    let part = (continues_page || data.listed.continues_page()).then_some(page_facts::Part {
        shown: shown_files,
        continues: continues_page,
    });
    if let Some(pagination) = pagination(&data, past_end, part) {
        value["pagination"] = pagination;
    }
    page_facts::disclose_filters(&mut value, &data, current);
    // Every page of a ref search states the index scope (a page can be read
    // on its own); the head the first page read rides the continuation.
    // A page read from the file its path names matched and listed lines at
    // one commit: no index scope to state.
    let head = if shown_files == 0 || data.read.is_some() {
        None
    } else {
        match index_head {
            Some(head) => head?,
            None => code_output::index_head(provider, query, context).await?,
        }
    };
    // The rest of a part's page is the same page again (`add_next` names
    // the page after the one it is given), carrying what its parts showed.
    let continued = if continues_page {
        current - 1
    } else {
        data.last
    };
    add_next(
        &mut value,
        ToolId::GhSearchCode,
        &walked(query, &data, head.as_deref(), within),
        continued,
        more,
    );
    // A file not read, or listing a run of its hit lines, has a `readHits`
    // read of the rest.
    let hits_unlisted = reads.holds_back_hits();
    add_reads(&mut value, reads);
    if shown_files > 0 && data.read.is_none() {
        code_output::disclose_index_ref(provider, &mut value, query, resolved_sha, head, context)
            .await?;
    }
    disclose_completeness(&mut value, query, &data, (current, more), hits_unlisted);
    let mut output = ToolData::from(value);
    output.diagnostics.continues_page = continues_page;
    disclose_incomplete(&mut output, &data);
    // No file GitHub returned, or none the path filters kept on a last page.
    // A file too large to scan is no absence: nothing of it was checked.
    let unscanned = data
        .read
        .as_ref()
        .is_some_and(|read| read.unscanned.is_some());
    if (data.fetched == 0 || (shown_files == 0 && !more && !past_end)) && !unscanned {
        output.status = Some("empty");
    }
    if data.fetched == 0 && data.incomplete && query.repo.is_none() {
        code_output::owner_exists(&query.owner, &provider.transport, context).await?;
    }
    let filtered_empty = shown_files == 0 && !more && data.left_out.total() > 0;
    if !past_end && (data.fetched == 0 || filtered_empty) {
        match data.read.as_ref() {
            Some(read) if filtered_empty => {
                output.data["coverage"] = json!({
                    "state":"complete",
                    "reason":format!("Path filters excluded {} at {}", read.path, read.commit),
                });
            }
            Some(read) => empty::read_file(query, read, &mut output),
            None => {
                let source = if data.fetched == 0 {
                    empty::IndexMiss::NoCandidates(checked)
                } else {
                    empty::IndexMiss::Filtered
                };
                empty::page(
                    provider,
                    query,
                    context,
                    source,
                    recovery_pin.as_deref(),
                    withholds,
                    &mut output,
                )
                .await?;
            }
        }
    }
    // A page read from the file its path names used no index.
    if data.read.is_none() {
        disclose_coverage(&mut output, provider.transport.endpoint());
    }
    octocode_runtime_base::response::result::finish_calls(&mut output.data);
    Ok(output)
}

/// What a `fields` pick always keeps of a code row: its identity (path, and
/// repository) and the facts that qualify its lines
/// (where else the same evidence sits, a file at the ref with no hit line,
/// whether the lines were read at the ref, the commit they were read at, the
/// declarations its listed lines declare, stated only beside `matches`, and
/// the `readHits` call holding its read). No
/// `fields` value names one but `path`: naming it would change nothing.
const CODE_ROW_ID: &[&str] = &[
    "owner",
    "repo",
    "path",
    "alsoAt",
    "matchCount",
    "atRef",
    "lineResolved",
    "commitSha",
    "declarations",
    "readHits",
];

/// The keys a pick keeps of a code row ([`CODE_ROW_ID`]): beside listed
/// `matches`, also `matchedLines`, the hits no listed row carries. Those
/// rows and that list are a row's hit lines together, so the list rides
/// every row that lists lines and states hits they leave out; a pick of it
/// beside `matches` is then never a field "no row has" when every hit is
/// listed.
pub(crate) fn row_id(fields: &[String]) -> Vec<&'static str> {
    let lists_rows = fields.is_empty() || fields.iter().any(|field| field == "matches");
    CODE_ROW_ID
        .iter()
        .copied()
        .chain(lists_rows.then_some("matchedLines"))
        .collect()
}

/// This tool's output for the shared response stages.
pub struct Output;
impl octocode_runtime_base::response::output::ToolOutput for Output {}
