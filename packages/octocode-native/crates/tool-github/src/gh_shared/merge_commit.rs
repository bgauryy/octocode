//! The commit a merged pull request landed as (`mergeCommitSha`).
//!
//! GitHub has a field for it (REST `merge_commit_sha`, GraphQL
//! `mergeCommit`), and its merged event names it. On an older pull request
//! the field still holds the last test merge, a commit of no branch, or
//! nothing; the event is right on every one. So GraphQL reads take the event,
//! in the same request, and a REST read, whose pull request names no event,
//! asks for it where the field cannot be trusted.
use serde_json::Value;

/// Pull requests merged from here on have the right commit in the field.
///
/// Sampled, not documented: on 2026-12-17 the field was compared with the
/// merged event of some 2,500 pull requests merged 2012 to 2026 in fourteen
/// repositories (flask, requests, cargo, rails, kubernetes, angular, node,
/// ansible, moby, servo, home-assistant, nixpkgs, meson, ruby), landed by
/// merge, squash and rebase. The field was wrong or empty on every one merged
/// before 2016-03-22, last on one merged 2016-03-22T22:54Z, and right on every
/// one merged from 2016-03-23 on. The bound lies nine months past that, so
/// being off costs one request and never states a wrong commit.
const FIELD_HOLDS_FROM: &str = "2017-01-01";

/// What a GraphQL pull request selects for [`landed`].
pub(crate) const SELECTION: &str = "mergeCommit { oid } mergedEvent: timelineItems(itemTypes:[MERGED_EVENT],last:1) { nodes { ... on MergedEvent { commit { oid } } } }";

/// Whether the field names the commit that landed for a pull request merged
/// at `merged_at` (an ISO 8601 time, which orders as text).
pub(crate) fn field_holds(merged_at: &str) -> bool {
    merged_at >= FIELD_HOLDS_FROM
}

/// The commit a GraphQL pull request merged at `merged_at` landed as: its
/// merged event's, else the field where it [holds](field_holds). `None` when
/// GitHub names neither.
pub(crate) fn landed<'a>(pull: &'a Value, merged_at: &str) -> Option<&'a str> {
    merged_event(pull).or_else(|| {
        pull.pointer("/mergeCommit/oid")?
            .as_str()
            .filter(|_| field_holds(merged_at))
    })
}

/// The commit of a GraphQL pull request's merged event, as [`SELECTION`]
/// reads it.
pub(crate) fn merged_event(pull: &Value) -> Option<&str> {
    pull.pointer("/mergedEvent/nodes/0/commit/oid")?
        .as_str()
        .filter(|oid| !oid.is_empty())
}

/// Stop at the merged event, even when it has no commit ID. Only a page
/// without the event needs the next page.
pub(crate) fn in_events(page: &Value) -> Option<&Value> {
    page.as_array()?
        .iter()
        .rev()
        .find(|event| event["event"] == "merged")
}
