//! The GraphQL pull request projected into the REST-shaped values the
//! tool consumes, with per-collection completeness.
use crate::gh_get_history_item::{source::carry_body_note, util::str_at};
use serde_json::{Value, json};

/// Whether a paginated PR sub-collection was fully returned by the GraphQL
/// query, returned in part that covers its first page (more pages remain),
/// left for REST, or not requested.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::gh_get_history_item) enum GraphqlCollection {
    Unused,
    Complete,
    /// The held nodes cover the first page; later pages remain.
    Partial,
    Incomplete,
}

pub(super) fn graphql_collection_state(pr: &Value, key: &str) -> GraphqlCollection {
    if pr
        .pointer(&format!("/{key}/pageInfo/hasNextPage"))
        .and_then(Value::as_bool)
        == Some(true)
        // A connection the token cannot read comes back `null` with the
        // cause in `errors[]`: missing, not empty.
        || pr.get(key).is_none_or(Value::is_null)
    {
        GraphqlCollection::Incomplete
    } else {
        GraphqlCollection::Complete
    }
}

pub(super) fn map_graphql_pr_metadata(pr: &Value) -> Value {
    let labels = pr
        .pointer("/labels/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| str_at(value, "/name").map(str::to_owned))
        .map(Value::String)
        .collect::<Vec<_>>();
    let labels_truncated = pr
        .pointer("/labels/pageInfo/hasNextPage")
        .and_then(Value::as_bool)
        == Some(true);
    let mut raw = json!({
        "number": pr.get("number"),
        "title": pr.get("title"),
        "html_url": pr.get("url"),
        // GraphQL reports OPEN/CLOSED/MERGED; the public contract (and the REST
        // shape this projects into) uses lowercase open/closed/merged.
        "state": str_at(pr, "/state").map(str::to_ascii_lowercase),
        "draft": pr.get("isDraft"),
        "merged_at": pr.get("mergedAt"),
        "merged_by": actor_user(pr, "mergedBy"),
        "merge_commit_sha": str_at(pr, "/mergedAt")
            .and_then(|merged_at| crate::gh_shared::merge_commit::landed(pr, merged_at)),
        "user": author_user(pr),
        "labels": labels,
        "labels_truncated": labels_truncated,
        // The target-branch tip GitHub recorded for the PR (`baseCommitSha`).
        "base": { "ref": pr.get("baseRefName"), "sha": pr.get("baseRefOid") },
        "head": { "ref": pr.get("headRefName"), "sha": pr.get("headRefOid") },
        "created_at": pr.get("createdAt"),
        "updated_at": pr.get("updatedAt"),
        "closed_at": pr.get("closedAt"),
        "comments": pr.pointer("/comments/totalCount"),
        "commits": pr.pointer("/commitsCount/totalCount"),
        // GraphQL only: REST has no review-thread total.
        "review_threads": pr.pointer("/reviewThreads/totalCount"),
        "changed_files": pr.get("changedFiles"),
        "additions": pr.get("additions"),
        "deletions": pr.get("deletions"),
    });
    // A selected body is GitHub's (null when empty); an unselected one is
    // left out, so readers tell "no body" from "not read".
    if let Some(body) = pr.get("body") {
        raw["body"] = body.clone();
        carry_body_note(pr, &mut raw);
    }
    raw
}

/// Each node of the connection at `pointer`, mapped by `row`.
fn nodes(pr: &Value, pointer: &str, row: impl Fn(&Value) -> Value) -> Vec<Value> {
    pr.pointer(pointer)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(row)
        .collect()
}

fn file_status(node: &Value) -> Option<&'static str> {
    match str_at(node, "/changeType")? {
        "ADDED" => Some("added"),
        "DELETED" => Some("removed"),
        "MODIFIED" => Some("modified"),
        "RENAMED" => Some("renamed"),
        _ => None,
    }
}

/// The GraphQL file representation must preserve every selected inventory field.
/// It has no old path for renames; those and unsupported statuses require REST.
pub(super) fn files_have_complete_metadata(pr: &Value) -> bool {
    pr.pointer("/files/nodes")
        .and_then(Value::as_array)
        .is_some_and(|files| {
            files.iter().all(|file| {
                file_status(file).is_some_and(|status| status != "renamed")
                    && str_at(file, "/path").is_some_and(|path| !path.is_empty())
                    && file.get("additions").is_some_and(Value::is_u64)
                    && file.get("deletions").is_some_and(Value::is_u64)
            })
        })
}

pub(in crate::gh_get_history_item) fn map_graphql_files(pr: &Value) -> Vec<Value> {
    nodes(pr, "/files/nodes", |node| {
        json!({
            "filename": str_at(node, "/path").unwrap_or(""),
            "additions": node.get("additions"),
            "deletions": node.get("deletions"),
            "status": file_status(node).unwrap_or("modified")
        })
    })
}

/// The REST login of the GraphQL actor at `node[field]`, `None` where it
/// names none. GraphQL drops the `[bot]` suffix REST gives app accounts, so
/// a `Bot` gets it back and every read names the same person alike: each
/// document that selects an actor's `login` selects its `__typename`.
pub(in crate::gh_get_history_item) fn actor_login(node: &Value, field: &str) -> Option<String> {
    let actor = node.get(field)?;
    let login = str_at(actor, "/login").filter(|login| !login.is_empty())?;
    Some(
        if str_at(actor, "/__typename") == Some("Bot") && !login.ends_with("[bot]") {
            format!("{login}[bot]")
        } else {
            login.to_owned()
        },
    )
}

const GHOST_LOGIN: &str = "ghost";
const USER_TYPE: &str = "User";

/// The REST `type` of a GraphQL actor (`User`, `Bot`, `Organization`, `Mannequin`).
fn actor_type(actor: Option<&Value>, login: &str) -> &'static str {
    match actor.and_then(|actor| str_at(actor, "/__typename")) {
        Some("Bot") => "Bot",
        Some("Organization") => "Organization",
        Some("Mannequin") => "Mannequin",
        Some("User") => USER_TYPE,
        _ if login.ends_with("[bot]") => "Bot",
        _ => USER_TYPE,
    }
}

/// The REST user object (`{"login", "type"}`) of the GraphQL actor at
/// `node[field]`, `None` where it names none.
fn actor_user(node: &Value, field: &str) -> Option<Value> {
    let login = actor_login(node, field)?;
    let kind = actor_type(node.get(field), &login);
    Some(json!({ "login": login, "type": kind }))
}

/// The REST `user` object for `node.author`: GitHub's `ghost` `User` when
/// GraphQL returns a null or unstated author (deleted actor or mannequin).
fn author_user(node: &Value) -> Value {
    actor_user(node, "author").unwrap_or_else(|| json!({ "login": GHOST_LOGIN, "type": USER_TYPE }))
}

pub(in crate::gh_get_history_item) fn map_graphql_comments(pr: &Value) -> Vec<Value> {
    nodes(pr, "/commentsConn/nodes", |node| {
        let mut row = json!({
            "id": node.get("databaseId").cloned().unwrap_or_else(|| node["id"].clone()),
            "body": node.get("body"),
            "user": author_user(node),
            "created_at": node.get("createdAt"),
            // The REST rule: an edited comment states when (`map_comments`).
            "updated_at": node.get("updatedAt"),
            "html_url": node.get("url"),
        });
        carry_body_note(node, &mut row);
        row
    })
}

pub(in crate::gh_get_history_item) fn map_graphql_reviews(pr: &Value) -> Vec<Value> {
    nodes(pr, "/reviews/nodes", |node| {
        // The REST review shape: numeric id and the reviewed commit.
        let mut row = json!({
            "id": node.get("databaseId"),
            "user": author_user(node),
            "state": node.get("state"),
            "body": node.get("body"),
            "submitted_at": node.get("submittedAt"),
            "commit_id": node.pointer("/commit/oid"),
        });
        carry_body_note(node, &mut row);
        row
    })
}

pub(in crate::gh_get_history_item) fn map_graphql_commits(pr: &Value) -> Vec<Value> {
    nodes(pr, "/commits/nodes", |node| {
        // The REST shape: the GitHub account beside the git identity.
        json!({
            "sha": str_at(node, "/commit/oid").unwrap_or(""),
            "author": str_at(node, "/commit/author/user/login").map(|login| json!({"login": login})),
            "commit": {
                // Full message (headline + body), like the REST shape;
                // the headline is only a fallback for older servers.
                "message": str_at(node, "/commit/message")
                    .or_else(|| str_at(node, "/commit/messageHeadline"))
                    .unwrap_or(""),
                "author": {
                    "name": str_at(node, "/commit/author/name").unwrap_or("unknown"),
                    "date": str_at(node, "/commit/authoredDate").unwrap_or("")
                },
                // The date a commit row shows (`commit::commit_date`).
                "committer": {"date": str_at(node, "/commit/committedDate")}
            }
        })
    })
}
