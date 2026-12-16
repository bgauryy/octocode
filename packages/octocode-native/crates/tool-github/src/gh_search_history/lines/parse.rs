//! Lines read back as the objects they spell (test builds): what a reader
//! of the published grammar recovers, so tests assert facts, not spellings.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a fixture for this crate's and dependent crates' tests: a line that does not read back fails its test at once"
)]
use serde_json::{Map, Value, json};

/// Statuses GitHub gives a run before its conclusion.
const RUN_STATUSES: &[&str] = &[
    "queued",
    "in_progress",
    "completed",
    "waiting",
    "requested",
    "pending",
];

/// Row `index` of `data[collection]` as its object: a line read back with
/// the page's own facts (one repository's `owner` and `repo`, the run's
/// workflow from `workflows`); an object row as it is, with the page's
/// repository.
pub(crate) fn row(data: &Value, collection: &str, index: usize) -> Value {
    let mut row = line_row(data, collection, index);
    // One repository's identity is the page's, stated once.
    if collection != "workflowRuns"
        && let Some(object) = row.as_object_mut()
        && !object.contains_key("owner")
        && let (Some(owner), Some(repo)) = (data.get("owner"), data.get("repo"))
    {
        object.insert("owner".into(), owner.clone());
        object.insert("repo".into(), repo.clone());
    }
    row
}

/// Row `index` of `data[collection]` as the line or object it spells,
/// without the page's identity.
pub(crate) fn line_row(data: &Value, collection: &str, index: usize) -> Value {
    let row = &data[collection][index];
    let Some(line) = row.as_str() else {
        return row.clone();
    };
    // A line a `fields` pick left the title out of has no separator.
    let (head, title) = line.split_once(": ").unwrap_or((line, ""));
    let titled = line.contains(": ");
    let tokens = head.split(' ').collect::<Vec<_>>();
    let mut object = Map::new();
    let mut put = |key: &str, value: Value| {
        object.insert(key.to_owned(), value);
    };
    // A head slot of `-` states nothing: the pick left it out.
    let slot = |at: usize| (tokens[at] != "-").then(|| json!(tokens[at]));
    match collection {
        "pullRequests" | "issues" => {
            match tokens[0].split_once('#') {
                Some((name, number)) => {
                    let (owner, repo) = name.split_once('/').expect("owner/repo");
                    put("owner", json!(owner));
                    put("repo", json!(repo));
                    put("number", json!(number.parse::<u64>().expect("number")));
                }
                None => put("number", json!(tokens[0].parse::<u64>().expect("number"))),
            }
            if let Some(value) = slot(1) {
                put("createdAt", value);
            }
            if let Some(value) = slot(2) {
                put("author", value);
            }
            if titled {
                put("title", json!(title));
            }
            for fact in &tokens[3..] {
                if let Some(at) = fact.strip_prefix("merged@") {
                    put("state", json!("merged"));
                    put("mergedAt", json!(at));
                } else if let Some(at) = fact.strip_prefix("updated@") {
                    put("updatedAt", json!(at));
                } else if let Some((key, value)) = fact.split_once('=') {
                    let key = match key {
                        "base" => {
                            put("baseRef", json!(value));
                            continue;
                        }
                        "comments" => "commentsCount",
                        "totalComments" => "totalCommentsCount",
                        "reactions" => "reactionCount",
                        other => panic!("unknown fact {other}"),
                    };
                    put(
                        key,
                        value
                            .parse::<u64>()
                            .map_or_else(|_| json!(value), |n| json!(n)),
                    );
                } else {
                    put("state", json!(fact));
                }
            }
        }
        "commits" => {
            put("commitSha", json!(tokens[0]));
            if let Some(value) = slot(1) {
                put("committedAt", value);
            }
            if let Some(value) = slot(2) {
                put("author", value);
            }
            if titled {
                put("messageHeadline", json!(title));
            }
            let mut files = Vec::new();
            for fact in &tokens[3..] {
                if *fact == "merge" {
                    put("merge", json!(true));
                } else if let Some(who) = fact.strip_prefix("committer=") {
                    put("committer", json!(who));
                } else {
                    files.push(json!(fact));
                }
            }
            if !files.is_empty() {
                put("files", Value::Array(files));
            }
        }
        "workflowRuns" => {
            put("runId", json!(tokens[0].parse::<u64>().expect("run id")));
            if let Some(value) = slot(1) {
                put("createdAt", value);
            }
            if let Some(value) = slot(2) {
                put("author", value);
            }
            if RUN_STATUSES.contains(&tokens[3]) {
                put("status", json!(tokens[3]));
            } else {
                put("status", json!("completed"));
                put("conclusion", json!(tokens[3]));
            }
            if !title.is_empty() {
                put("title", json!(title));
            }
            let mut workflow = None;
            for fact in &tokens[4..] {
                if let Some(number) = fact.strip_prefix('#') {
                    put(
                        "runNumber",
                        json!(number.parse::<u64>().expect("run number")),
                    );
                } else if let Some(at) = fact.strip_prefix("updated@") {
                    put("updatedAt", json!(at));
                } else if let Some((key, value)) = fact.split_once('=') {
                    match key {
                        "event" => put("event", json!(value)),
                        "ref" => put("headRef", json!(value)),
                        "sha" => put("headCommitSha", json!(value)),
                        "attempt" => put("attempt", json!(value.parse::<u64>().expect("n"))),
                        "pr" => put(
                            "pullRequests",
                            json!(
                                value
                                    .split(',')
                                    .map(|n| n.parse::<u64>().expect("pr"))
                                    .collect::<Vec<_>>()
                            ),
                        ),
                        "workflow" => workflow = Some(value.to_owned()),
                        other => panic!("unknown fact {other}"),
                    }
                }
            }
            let workflows = data["workflows"].as_object().expect("workflows");
            let path = workflow.unwrap_or_else(|| {
                assert_eq!(
                    workflows.len(),
                    1,
                    "a line names its workflow on a page of several"
                );
                workflows.keys().next().cloned().unwrap_or_default()
            });
            put("name", workflows[&path].clone());
            put("workflow", json!(path));
        }
        other => panic!("no line grammar for {other}"),
    }
    Value::Object(object)
}

/// Every row of `data[collection]` as its object ([`row`]).
pub(crate) fn rows(data: &Value, collection: &str) -> Vec<Value> {
    (0..data[collection].as_array().map_or(0, Vec::len))
        .map(|index| row(data, collection, index))
        .collect()
}
