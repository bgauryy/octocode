//! One exit: while a section the read asked for has more, the row's one
//! linear walk, `next.nextPage`, continues it, and the runtime states that
//! walk as the reply's top-level `next`. Several open sections of one row
//! continue in one call of several query rows, each narrowed to its own
//! section, so following only the top-level `next` reaches everything the
//! read asked for, each item once. A `next.<section>` that stays on a row is
//! a branch the read did not ask for (a summary's file list, one patch).
use super::HistoryItemRequest;
use super::sections::Section;
use octocode_contract_types::GhGetHistoryItemQuery;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::continuations::LINEAR_WALK;
use octocode_runtime_base::response::result::Continuation;
use serde_json::{Map, Value, json};

/// The section walks a row may carry, in the order their rows join the one
/// walk (the published section order).
const SECTION_WALKS: [&str; 10] = [
    "body",
    "files",
    "patches",
    "comments",
    "commentBody",
    "reviewComments",
    "reviews",
    "reviewBody",
    "commits",
    "log",
];

/// Whether the walk `name` continues a section `query` asked for.
fn asked(query: &HistoryItemRequest, name: &str) -> bool {
    let read = query.sections();
    match name {
        "body" => read.has(Section::Body),
        "files" => read.lists_files(),
        "patches" => read.has(Section::Patches),
        "comments" => read.has(Section::Comments),
        "reviewComments" => read.has(Section::ReviewComments),
        "commentBody" => read.has(Section::Comments) || read.has(Section::ReviewComments),
        "reviews" | "reviewBody" => read.has(Section::Reviews),
        "commits" => read.lists_commits(),
        // A job's log read asks for that log; a run read's log tails
        // continue as branches.
        "log" => {
            matches!(&query.query, GhGetHistoryItemQuery::WorkflowRun(run) if run.job_id.is_some())
        }
        _ => false,
    }
}

/// Every row of the read's `data` ([`join_walks`]): the commit, comparison
/// or run itself, each pull request, each issue.
pub(super) fn one_exit(query: &HistoryItemRequest, data: &mut Value) {
    join_walks(query, data);
    state_patch_gaps(data);
    for collection in ["pullRequests", "issues"] {
        for row in data
            .get_mut(collection)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            join_walks(query, row);
            state_patch_gaps(row);
        }
    }
}

/// A row listing a changed file GitHub sent no patch for (each file row
/// says why: `patchUnavailable`) lacks that diff: the row states the gap as
/// its declared reason. A credential file withheld by the path policy is
/// the whole served answer for it, no gap.
fn state_patch_gaps(row: &mut Value) {
    let gap = row
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|file| file.get("patchUnavailable").and_then(Value::as_str))
        .any(|reason| reason != super::inventory::WITHHELD);
    if gap {
        octocode_runtime_base::response::paging::mark_partial(
            row,
            octocode_runtime_base::response::paging::PartialReason::PatchUnavailable,
            &[],
        );
    }
}

/// The asked sections' walks of `row` as its one `next.nextPage`: the query
/// rows of a walk already there first, then each section's in
/// [`SECTION_WALKS`] order.
fn join_walks(query: &HistoryItemRequest, row: &mut Value) {
    let Some(next) = row.get_mut("next").and_then(Value::as_object_mut) else {
        return;
    };
    if !SECTION_WALKS
        .iter()
        .any(|name| next.contains_key(*name) && asked(query, name))
    {
        return;
    }
    let mut rows = Vec::new();
    let mut take = |next: &mut Map<String, Value>, name: &str| {
        if let Some(call) = next.shift_remove(name) {
            rows.extend(
                call.pointer("/input/queries")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
    };
    take(next, LINEAR_WALK);
    for name in SECTION_WALKS {
        if asked(query, name) {
            take(next, name);
        }
    }
    let call =
        Continuation::continued_input(ToolId::GhGetHistoryItem, json!({"queries": rows})).build();
    next.insert(LINEAR_WALK.to_owned(), call);
}
