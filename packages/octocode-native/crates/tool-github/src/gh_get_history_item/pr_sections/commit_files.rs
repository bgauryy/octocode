use super::super::Source;
use super::super::filter::FileFilter;
use super::super::window::{
    COMMIT_FILE_BATCH, MAX_COMMIT_FILE_BATCHES, WindowSpec, commit_file_items, load_window_with,
};
use super::super::{HistoryItemRequest, gh_get_history_item_query};
use octocode_contract_types::GhGetHistoryItemQuery;
use octocode_github::{ProviderError, RequestContext};
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::response::result::wire_query;
use serde_json::{Value, json};

pub(super) async fn first_page(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    sha: &str,
    filter: FileFilter<'_>,
    page_size: usize,
    context: &RequestContext,
) -> Result<(Vec<Value>, Value), ProviderError> {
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
            page_size,
            filtered: !filter.is_trivial(),
            provider_total: None,
            prefetched: None,
        },
        |file| filter.matches(file),
        commit_file_items,
        context,
    )
    .await?;
    loaded.mark_commit_file_limit();
    Ok(loaded
        .state
        .paginate(filter.apply(loaded.items).kept, Some(1), Some(page_size)))
}

pub(super) fn next_page(
    query: &HistoryItemRequest,
    sha: &str,
    page: u64,
    page_size: usize,
) -> Option<Value> {
    let mut row = json!({"operation":"commit","owner":gh_get_history_item_query::owner(query),
        "repo":gh_get_history_item_query::repo(query),"ref":sha,
        "sections":["files"],"page":page,"pageSize":page_size});
    for key in [
        "include",
        "pathRegex",
        "fileStatus",
        "matchString",
        "caseMode",
        "regexEngine",
    ] {
        if let Some(value) = query.public.get(key) {
            row[key] = value.clone();
        }
    }
    Some(Continuation::continued_query(wire_query::<GhGetHistoryItemQuery>(row)?).build())
}
