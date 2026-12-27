//! Empty-search diagnosis and executable recovery routes.
use super::search_page::{FileRead, Unmet};
use super::{code_output, leads};
use octocode_contract_types::GhSearchCodeQuery;
use octocode_github::{GitHubProvider, ProviderError, RepositoryMetadata, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, ToolData, fresh_query_row, query_row};
use serde_json::json;

/// A page the index left empty, or one the path filters emptied.
pub(super) enum IndexMiss {
    NoCandidates(Option<RepositoryMetadata>),
    Filtered,
}

/// Why a search is empty, with the route that verifies it.
pub(super) async fn page(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    context: &RequestContext,
    source: IndexMiss,
    pinned: Option<&str>,
    withholds: super::Withholds<'_>,
    output: &mut ToolData,
) -> Result<(), ProviderError> {
    let value = &mut output.data;
    // Keep the original ref in the diagnosis and the executable retry.
    // Only verification reads and listings use its resolved commit.
    let pinned_query = pinned.and_then(|sha| {
        Some(GhSearchCodeQuery {
            ref_: Some(sha.try_into().ok()?),
            ..query.clone()
        })
    });
    let verify = pinned_query.as_ref().unwrap_or(query);
    let withheld = query
        .path
        .as_deref()
        .is_some_and(|path| withholds(path.trim_matches('/')));
    code_output::scope_leads(value, &mut output.diagnostics, verify, withheld);
    let IndexMiss::NoCandidates(checked) = source else {
        // GitHub did return files. Do not repeat metadata or claim an index
        // miss just because every candidate failed a path filter.
        let mut coverage = super::page_facts::coverage(true, provider.transport.endpoint())
            .unwrap_or_else(|| json!({}));
        coverage["reason"] = json!(
            "No new default-branch candidates after path filters on this page. Absence unproven. List the scope and batch reads at one commit per repo."
        );
        value["coverage"] = coverage;
        return Ok(());
    };
    let scope =
        code_output::empty_scope(value, query, &provider.transport, checked, context).await?;
    // An archived repository's empty answer is its coverage, with the
    // listing as recovery: no search-side lead or hint applies to it.
    let unindexed = scope.archived;
    let default_branch = scope.default_branch.as_deref();
    // Any other empty index answer proves no absence either, in whatever
    // form it was asked and at whichever ref: the coverage says so once, and
    // the scope's listing checks it.
    if !unindexed {
        value["coverage"] =
            super::page_facts::index_returned_nothing(provider.transport.endpoint());
    }
    if !unindexed && code_output::path_mode_given_code(query) {
        // Path matching never sees file contents: search them instead.
        let mut content = fresh_query_row(ToolId::GhSearchCode, &query_row(query, &[]));
        content["matchIn"] = json!(["content"]);
        value["calls"]["findCode"] = Continuation::related(ToolId::GhSearchCode, content).build();
    }
    // Two spellings can exhaust the index without checking the requested
    // revision: the hint names it, beside the pinned leads.
    let off_index = code_output::unsearched_ref(query, default_branch).is_some();
    if !unindexed && off_index {
        octocode_runtime_base::response::result::add_hints(
            value,
            code_output::empty_hints(query, default_branch),
        );
        if !withheld && let Some(clone) = leads::unsearched_ref_clone(verify, None) {
            value["calls"]["cloneRef"] = clone;
        }
    }
    octocode_runtime_base::response::result::add_hints(
        value,
        code_output::qualifier_keyword_hints(&super::query::wanted(query)),
    );
    if !unindexed {
        octocode_runtime_base::response::result::add_hints(
            value,
            leads::restated_include_hint(query),
        );
    }
    // A broader index search strips ref. Never offer that scope change as
    // recovery for a missing revision or an unindexed repository.
    if !unindexed
        && code_output::requested_ref(query).is_none()
        && value["isPartial"] != true
        && let Some(broader) =
            leads::broaden_search(query, provider.transport.code_search_room(context))
    {
        octocode_runtime_base::response::broaden::set_broadened(
            value,
            &leads::narrowed_row(query),
            broader,
        );
    }
    or_repair(query, value);
    Ok(())
}

/// The empty page of a row answered from the file its `path` names: the
/// file was read whole at its commit, so the answer is complete over it, not
/// over an index, and says which of the row's tests the file fails, with the
/// read of the terms it does hold; keywords spelled as OR keep their repair. A path the
/// default branch's head does not hold in any case of its parts is complete
/// over that commit too: the listing of the deepest folder on its path the
/// commit holds, at that commit, is the one route on, and no lead reads or
/// searches the missing path again.
pub(super) fn read_file(query: &GhSearchCodeQuery, read: &FileRead, output: &mut ToolData) {
    let (path, commit) = (read.path.as_str(), read.commit.as_str());
    if let Some(unscanned) = read.unscanned {
        unscanned_file(query, read, unscanned, output);
        return;
    }
    if !read.found {
        output.data["coverage"] = json!({
            "state": "complete",
            "reason": format!("{path} is not at {commit}"),
        });
        let folder = crate::gh_shared::RepoPath {
            owner: query.owner.as_str(),
            repo: query.repo.as_deref().map_or("", String::as_str),
            path: &read.directory,
            reference: Some(commit),
        };
        output.data["calls"]["viewTree"] = folder.lead(ToolId::GhStructure).build();
        return;
    }
    let unmet = &read.unmet;
    output.data["coverage"] = json!({
        "state": "complete",
        "reason": format!("{path} was read whole at {commit}: {}", unmet_tests(unmet)),
    });
    if let Some(held) = leads::held_terms_read(query, path, commit, &unmet.held) {
        crate::gh_shared::ensure_calls(&mut output.data);
        output.data["calls"]["read"] = held;
    }
    octocode_runtime_base::response::result::add_hints(
        &mut output.data,
        code_output::qualifier_keyword_hints(&super::query::wanted(query)),
    );
    or_repair(query, &mut output.data);
}

/// The tests the file fails, each in the row's own field and terms.
fn unmet_tests(unmet: &Unmet) -> String {
    let listed = |terms: &[String]| {
        let quoted: Vec<_> = terms.iter().map(|term| format!("`{term}`")).collect();
        quoted.join(", ")
    };
    let mut failed = Vec::new();
    if !unmet.name.is_empty() {
        failed.push(format!("its name fails {}", unmet.name.join(" and ")));
    }
    if !unmet.keywords.is_empty() {
        failed.push(format!(
            "it lacks {} (a hit holds every keyword)",
            listed(&unmet.keywords)
        ));
    }
    if !unmet.excluded.is_empty() {
        failed.push(format!(
            "it holds {}, which NOT excludes",
            listed(&unmet.excluded)
        ));
    }
    if !unmet.alternatives.is_empty() {
        failed.push(format!(
            "it holds no matchString, read as literal text: {}",
            listed(&unmet.alternatives)
        ));
    }
    failed.join("; ")
}

/// A file over the read bound: none of it was scanned, so the page is
/// partial (`fileTooLarge`), its coverage states the file's size, the bound
/// and the range scanned (none), and a ghGetFileContent `matchString` read at
/// the commit, which reads bodies up to the provider's own limit, checks it.
fn unscanned_file(
    query: &GhSearchCodeQuery,
    read: &FileRead,
    unscanned: super::search_page::Unscanned,
    output: &mut ToolData,
) {
    let (path, commit) = (read.path.as_str(), read.commit.as_str());
    let size = unscanned
        .size
        .map_or_else(|| " is".to_owned(), |size| format!(" is {size} bytes,"));
    output.data["coverage"] = json!({
        "state": "partial",
        "reason": format!(
            "{path} at {commit}{size} over the {}-byte read bound: none of it was scanned",
            unscanned.bound
        ),
    });
    octocode_runtime_base::response::paging::mark_partial(
        &mut output.data,
        octocode_runtime_base::response::paging::PartialReason::FileTooLarge,
        &[],
    );
    if let Some(read) = leads::file_check_read(query, path, commit) {
        crate::gh_shared::ensure_calls(&mut output.data);
        // The one call that checks the file, as every read of hit lines the
        // page does not list: its `readHits`.
        output.data["calls"]["readHits"] =
            Continuation::continued_input(ToolId::GhGetFileContent, json!({"queries": [read]}))
                .build();
    }
}

/// Keywords spelled as OR, which code search does not support: the split
/// into one row per alternative.
fn or_repair(query: &GhSearchCodeQuery, value: &mut serde_json::Value) {
    if let Some(split) = leads::or_split(query) {
        octocode_runtime_base::response::result::add_hints(
            value,
            [
                "keywords hold OR, which code search does not support: run the related[] ghSearchCode request, one row per alternative.",
            ],
        );
        value["calls"]["repair"] = split;
    }
}
