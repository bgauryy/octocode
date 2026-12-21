use super::HitRun;
use crate::source_view::types::{HITS_RANGES_PER_READ, local_fetch_query};
use octocode_contract_types::LocalFetchQuery;

/// `ranges` reads of the spans the hit runs name, at most
/// [`HITS_RANGES_PER_READ`] ranges each, that together cover each span once.
pub(super) fn read_spans(q: &LocalFetchQuery, runs: &[HitRun<'_>]) -> Vec<LocalFetchQuery> {
    // Keep the hit index's declaration boundaries, but ask for their union
    // before chunking so a nested span cannot be read again in a later call.
    crate::line_spans::merge_spans(
        runs.iter().filter_map(|(span, _)| span.map(|(start, end, _)| (start, end))),
    )
        .chunks(HITS_RANGES_PER_READ)
        .filter_map(|chunk| {
            local_fetch_query::updated(
                q,
                serde_json::json!({
                    "matchString": null, "regexEngine": null, "caseMode": null,
                    "contextLines": null, "block": null,
                    "ranges": chunk.iter().map(|(start, end)| serde_json::json!({"startLine": start, "endLine": end})).collect::<Vec<_>>(),
                }),
            )
            .ok()
        })
        .collect()
}
