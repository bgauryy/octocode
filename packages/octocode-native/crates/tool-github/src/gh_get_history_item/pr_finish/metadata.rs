//! The pull-request metadata row of a summary read, and the slim header of a
//! section read.
use crate::gh_get_history_item::HistoryItemRequest;
use crate::gh_get_history_item::sections::Section;
use crate::gh_get_history_item::util::{clean_char_cut, nonzero, str_at, string};
use crate::gh_shared::dates::{utc_date, utc_value};
use octocode_runtime_base::response::result::remove_nulls;
use serde_json::{Value, json};

/// What a section read's row keeps of the header: the pull request's
/// identity (`number`, and on its first page `title` and `author`, which
/// the read's own request carries) and state, and the commits its files,
/// patches and parents are read at.
const SECTION_HEADER: &[&str] = &[
    "number",
    "title",
    "author",
    "state",
    "headCommitSha",
    "baseCommitSha",
    "mergeCommitSha",
    "mergedAt",
];

/// What a summary row keeps by default: the PR's identity, state, branches,
/// merge facts and size in files (`createdAt` is a required field of the
/// summary row). Everything else (labels, commit SHAs, other dates, counts, bot stats, the body's opening) is `sections:["stats"]`.
pub(super) const SUMMARY_FIELDS: &[&str] = &[
    "number",
    "title",
    "state",
    "draft",
    "author",
    "createdAt",
    "baseRef",
    "headRef",
    "closedAt",
    "mergedAt",
    "mergeCommitSha",
    "changedFileCount",
];

/// The raw pull request's key for GitHub's whole comment count, set when a
/// summary read it (GraphQL `totalCommentsCount`); REST has no such field.
pub(in crate::gh_get_history_item) const WHOLE_COUNT_KEY: &str = "total_comments";

/// The raw pull request's key for what bots wrote in each discussion
/// section, set when a summary counted it
/// ([`crate::gh_get_history_item::graphql::bot_entries`]).
pub(in crate::gh_get_history_item) const BOT_ENTRIES_KEY: &str = "bot_entries";

/// Characters a summary's `bodyPreview` shows.
const BODY_PREVIEW_CHARS: usize = 300;

/// The opening of a pull request's or an issue's body (already as GitHub
/// shows it: [`crate::gh_get_history_item::text::shown`]) with whitespace
/// runs collapsed; a cut preview ends with `…` (`sections:["body"]` reads it
/// whole). `None`: the body shows nothing.
pub(in crate::gh_get_history_item) fn body_preview(body: &str) -> Option<String> {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return None;
    }
    if flat.chars().count() <= BODY_PREVIEW_CHARS {
        return Some(flat);
    }
    // Never inside a redaction marker: it is whole or left out.
    let end = clean_char_cut(&flat, 0, BODY_PREVIEW_CHARS);
    let mut preview = flat.chars().take(end).collect::<String>();
    preview.push('…');
    Some(preview)
}

pub(in crate::gh_get_history_item) fn pr_metadata(
    raw: &Value,
    query: &HistoryItemRequest,
) -> Value {
    let merged = raw.get("merged_at").is_some_and(|v| !v.is_null());
    let labels = raw
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| str_at(v, "/name").map(str::to_owned))
        })
        .collect::<Vec<_>>();
    // The body is opt-in (`sections:["body"]`, offered by the menu): the
    // summary names the change. A merged PR's close time is its merge time:
    // `closedAt` is stated beside `mergedAt` only when the two differ.
    let closed = raw.get("closed_at").filter(|closed| !closed.is_null());
    let closed_apart = closed.filter(|closed| Some(*closed) != raw.get("merged_at"));
    let state = if merged {
        "merged"
    } else {
        str_at(raw, "/state").unwrap_or("open")
    };
    // Only an open pull request's last update says whether it is still
    // moving; a merged or closed one states when it ended.
    let updated = (state == "open")
        .then(|| raw.get("updated_at").filter(|updated| updated.is_string()))
        .flatten();
    let mut row = json!({
        "number": raw["number"],
        "title": string(raw.get("title")),
        "state": state,
        "draft": raw.get("draft").and_then(Value::as_bool).filter(|v|*v),
        "author": str_at(raw,"/user/login").unwrap_or(""),
        "labels": (!labels.is_empty()).then_some(labels),
        // Summary labels come from REST; section headers omit label fields.
        "labelsClipped": raw.get("labels_truncated").and_then(Value::as_bool).filter(|v| *v),
        "baseRef": str_at(raw,"/base/ref").filter(|v|!v.is_empty()),
        "headRef": str_at(raw,"/head/ref").filter(|v|!v.is_empty()),
        "headCommitSha": str_at(raw,"/head/sha").filter(|v|!v.is_empty()),
        // The target-branch tip GitHub recorded for the PR: not the diff's
        // old side (that is the merge base, which `readParent` reads).
        "baseCommitSha": str_at(raw,"/base/sha").filter(|v|!v.is_empty()),
        "createdAt": utc_date(str_at(raw, "/created_at")),
        "updatedAt": utc_value(updated),
        "closedAt": utc_value(closed_apart),
        "mergedAt": utc_value(raw.get("merged_at")),
        // Who merged it (a bot's login included), where GitHub names one.
        "mergedBy": merged.then(|| str_at(raw,"/merged_by/login")).flatten().filter(|v|!v.is_empty()),
        // Only a merged PR has a real merge commit (open PRs expose GitHub's
        // test-merge SHA, which is not on the base branch).
        "mergeCommitSha": merged.then(|| str_at(raw,"/merge_commit_sha")).flatten().filter(|v|!v.is_empty()),
        // Each count is the entries of the section its name says: the
        // conversation (`comments`) and the inline review comments
        // (`reviewComments`), as REST counts them.
        "commentsCount": nonzero(raw.get("comments")),
        "reviewCommentsCount": nonzero(raw.get("review_comments")),
        // GitHub's whole count (conversation, inline review comments and
        // review bodies), the one ghSearchHistory sorts and filters by,
        // once the read has it (`summary_counts`).
        "totalCommentsCount": nonzero(raw.get(WHOLE_COUNT_KEY)),
        // What bots and apps wrote in each discussion section, so a read of
        // one can leave them out (`bots:false`) knowing what that leaves.
        "botEntries": raw.get(BOT_ENTRIES_KEY),
        "commitCount": nonzero(raw.get("commits")),
        // Review threads (GraphQL only): REST counts review comments, a
        // different unit, so a REST read leaves this out.
        "reviewThreadsCount": nonzero(raw.get("review_threads")),
        "changedFileCount": nonzero(raw.get("changed_files")),
        "additions": nonzero(raw.get("additions")),
        "deletions": nonzero(raw.get("deletions")),
    });
    // `stats` previews what the PR says; `sections:["body"]` holds the whole body.
    if query.sections().has(Section::Stats)
        && let Some(preview) = str_at(raw, "/body").and_then(body_preview)
    {
        row["bodyPreview"] = json!(preview);
    }
    remove_nulls(&mut row);
    // A section read answers with its sections: the row names the pull
    // request (`number`, `state`) and the commits a next read is made at
    // (`headCommitSha`, which its pages are pinned to, `baseCommitSha` and a merged
    // one's `mergeCommitSha`), and leaves the rest of the header to the
    // summary read (no `sections`). A later page continues a row whose first
    // page said as much: it keeps what the contract requires.
    let later = crate::gh_get_history_item::gh_get_history_item_query::later_page(query);
    if let Some(fields) = row.as_object_mut() {
        if later {
            fields.retain(|key, _| matches!(key.as_str(), "number" | "state" | "headCommitSha"));
        } else if query.sections().is_summary() {
            if !query.sections().has(Section::Stats) {
                fields.retain(|key, _| SUMMARY_FIELDS.contains(&key.as_str()));
            }
        } else if !query.sections().has(Section::Stats) {
            // Each list the read asked for states how many entries the pull
            // request holds on its first page: a filter or a page shows fewer,
            // and the walk's later pages restate none.
            let read = query.sections();
            let counted = |key: &str| match key {
                "changedFileCount" => read.lists_files(),
                "commentsCount" => read.has(Section::Comments),
                "reviewCommentsCount" => read.has(Section::ReviewComments),
                "commitCount" => read.lists_commits(),
                _ => false,
            };
            fields.retain(|key, _| SECTION_HEADER.contains(&key.as_str()) || counted(key));
        }
    }
    row
}
