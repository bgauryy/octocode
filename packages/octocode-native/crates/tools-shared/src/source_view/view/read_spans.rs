use super::HitRun;
use crate::source_view::types::{HITS_RANGES_PER_READ, local_fetch_query};
use octocode_contract_types::LocalFetchQuery;
use std::collections::HashSet;

/// The distinct declaration spans the hit runs sit in, in first-seen order.
/// A run outside any declaration has no span and adds none.
fn distinct_spans(runs: &[HitRun<'_>]) -> Vec<(usize, usize)> {
    let mut seen = HashSet::new();
    runs.iter()
        .filter_map(|(span, _)| span.map(|(line, end, _)| (line, end)))
        .filter(|span| seen.insert(*span))
        .collect()
}

/// `ranges` reads of the spans the hit runs name, at most
/// [`HITS_RANGES_PER_READ`] ranges each, that together cover each span once.
pub(super) fn read_spans(q: &LocalFetchQuery, runs: &[HitRun<'_>]) -> Vec<LocalFetchQuery> {
    distinct_spans(runs)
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
