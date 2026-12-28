//! Share repeated row keys only when every row is a prefix of the same ordered
//! columns. A short row omits trailing fields. Null stays distinct from absent.
use serde_json::{Map, Value};

pub(super) fn project(data: &mut Map<String, Value>, collection: &str) {
    if data.contains_key("columns") {
        return;
    }
    let Some(rows) = data.get_mut(collection).and_then(Value::as_array_mut) else {
        return;
    };
    let Some(columns) = pack(rows, r#""columns":[],"#.len(), |k| k.len() + 3) else {
        return;
    };
    let rows = data.shift_remove(collection);
    data.insert("columns".into(), Value::Array(columns));
    if let Some(rows) = rows {
        data.insert(collection.into(), rows);
    }
}

/// Pack a named list in place. Keeping the header with its rows lets one
/// advisory have several independent tables without a global key registry.
fn table(data: &mut Map<String, Value>, key: &str, allowed: &[&str]) {
    let Some(value) = data.get_mut(key) else {
        return;
    };
    let Value::Array(rows) = value else { return };
    if rows.len() < 2
        || !rows.iter().all(|row| {
            row.as_object()
                .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str())))
        })
    {
        return;
    }
    // A byte saved on quotes or a colon may be part of a single token.
    // For nested tables require the repeated key text alone to pay for the wrapper.
    let Some(mut columns) = pack(rows, r#"{"columns":[],"rows":}"#.len(), str::len) else {
        return;
    };
    let mut table = Map::new();
    let shared = labels(&mut columns, rows);
    if !shared.is_empty() {
        table.insert("shared".into(), Value::Object(shared));
    }
    table.insert("columns".into(), Value::Array(columns));
    table.insert("rows".into(), value.take());
    *value = Value::Object(table);
}

/// Hoist only labels common to every record, never IDs, times or evidence.
/// Charge the full wrapper per label, even if two labels could share it.
fn labels(columns: &mut Vec<Value>, rows: &mut [Value]) -> Map<String, Value> {
    let mut shared = Map::new();
    for key in ["type", "status", "conclusion"] {
        let Some(at) = columns.iter().position(|field| field == key) else {
            continue;
        };
        let Some(label) = rows.first().and_then(|row| row[at].as_str()) else {
            continue;
        };
        if label.is_empty()
            || label.len() * (rows.len() - 1) <= r#","shared":{}"#.len()
            || !rows
                .iter()
                .all(|row| row.as_array().is_some_and(|cells| cells.len() > 1) && row[at] == label)
        {
            continue;
        }
        shared.insert(key.to_owned(), Value::String(label.to_owned()));
        columns.remove(at);
        for cells in rows.iter_mut().filter_map(Value::as_array_mut) {
            cells.remove(at);
        }
    }
    shared
}

/// Only remove keys on explicit record lists. Dynamic paths, continuation
/// calls, split patches and new fields must retain their own names.
pub(super) fn history(data: &mut Map<String, Value>) {
    table(
        data,
        "jobs",
        &[
            "jobId",
            "name",
            "status",
            "conclusion",
            "startedAt",
            "completedAt",
            "steps",
        ],
    );
    patches(data);
    for key in ["pullRequests", "commits", "issues"] {
        if let Some(rows) = data.get_mut(key).and_then(Value::as_array_mut) {
            for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                patches(row);
                for &(section, fields) in DISCUSSION {
                    table(row, section, fields);
                }
            }
        }
    }
}

// The same record format covers discussion on issues and PRs. Leave
// continued bodies, per-commit file lists and unknown fields as objects.
const COMMENT_FIELDS: &[&str] = &[
    "id",
    "author",
    "bot",
    "body",
    "createdAt",
    "updatedAt",
    "path",
    "inReplyToId",
    "reviewId",
    "line",
    "endLine",
    "commitSha",
    "outdated",
    "side",
    "subjectType",
    "fullBodyChars",
];
const DISCUSSION: &[(&str, &[&str])] = &[
    ("comments", COMMENT_FIELDS),
    ("reviewComments", COMMENT_FIELDS),
    (
        "reviews",
        &[
            "id",
            "author",
            "bot",
            "state",
            "body",
            "fullBodyChars",
            "submittedAt",
            "commitSha",
        ],
    ),
    (
        "commits",
        &[
            "commitSha",
            "committedAt",
            "messageHeadline",
            "author",
            "messageBody",
        ],
    ),
];

fn patches(data: &mut Map<String, Value>) {
    if data
        .get("files")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .all(|row| row["path"].is_string() && row["patch"].is_string())
        })
    {
        table(
            data,
            "files",
            &["path", "change", "patch", "fullPatchChars", "matchCount"],
        );
    }
}

pub(super) fn security(data: &mut Map<String, Value>) {
    if let Some(items) = data.get_mut("advisories").and_then(Value::as_array_mut) {
        for item in items.iter_mut().filter_map(Value::as_object_mut) {
            table(item, "references", &["type", "url"]);
            table(item, "credits", &["login", "type"]);
        }
    }
}

pub(super) fn artifacts(data: &mut Map<String, Value>) {
    if let Some(items) = data.get_mut("artifacts").and_then(Value::as_array_mut) {
        for item in items.iter_mut().filter_map(Value::as_object_mut) {
            table(item, "advisories", &["id", "aliases", "fixedIn"]);
        }
    }
}

/// Price the entire header before moving any cells. Braces become brackets
/// at equal cost. A key's quotes and colon cost at least three bytes.
fn pack(rows: &mut [Value], overhead: usize, key_cost: fn(&str) -> usize) -> Option<Vec<Value>> {
    let widest = rows
        .iter()
        .filter_map(Value::as_object)
        .max_by_key(|r| r.len())?;
    if widest.is_empty() {
        return None;
    }
    let mut saved = 0;
    for row in &*rows {
        let fields = row.as_object()?;
        if fields.is_empty() || !fields.keys().eq(widest.keys().take(fields.len())) {
            return None;
        }
        saved += fields.keys().map(|k| key_cost(k)).sum::<usize>();
    }
    let cost = widest.keys().map(|k| key_cost(k)).sum::<usize>() + overhead;
    if saved <= cost {
        return None;
    }
    let columns = widest.keys().cloned().map(Value::String).collect();
    for row in rows {
        if let Value::Object(fields) = row.take() {
            *row = Value::Array(fields.into_iter().map(|(_, v)| v).collect());
        }
    }
    Some(columns)
}

/// Share equal field values only. A number and a head can occur in different
/// repositories, so neither implies equality of any other field.
pub(super) fn share_pull_request(envelope: &mut Map<String, Value>) {
    if envelope.contains_key("shared") {
        return;
    }
    let Some(rows) = envelope.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    let Some(mut prs) = rows
        .iter_mut()
        .map(single_pull_request)
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let Some((first, rest)) = prs.split_first_mut() else {
        return;
    };
    if rest.is_empty()
        || !first.get("number").is_some_and(Value::is_u64)
        || first
            .get("headCommitSha")
            .and_then(Value::as_str)
            .is_none_or(|sha| sha.len() <= r#","shared":{"pullRequest":{}}"#.len())
        || !rest.iter().all(|pr| {
            pr.get("number") == first.get("number")
                && pr.get("headCommitSha") == first.get("headCommitSha")
        })
    {
        return;
    }
    let mut common = Map::new();
    for key in [
        "number",
        "title",
        "author",
        "headCommitSha",
        "baseCommitSha",
        "mergedAt",
        "mergeCommitSha",
        "changedFileCount",
    ] {
        if let Some(value) = first.get(key)
            && (value.is_string() || value.is_u64())
            && rest.iter().all(|pr| pr.get(key) == Some(value))
            && let Some(field) = first.shift_remove(key)
        {
            common.insert(key.to_owned(), field);
            for pr in rest.iter_mut() {
                pr.shift_remove(key);
            }
        }
    }
    let mut shared = Map::new();
    shared.insert("pullRequest".into(), Value::Object(common));
    envelope.shift_insert(0, "shared".into(), Value::Object(shared));
}

fn single_pull_request(row: &mut Value) -> Option<&mut Map<String, Value>> {
    if row.get("status").is_some() || row.get("rowPart").is_some() || !row.get("index")?.is_u64() {
        return None;
    }
    let [pr] = row
        .get_mut("data")?
        .get_mut("pullRequests")?
        .as_array_mut()?
        .as_mut_slice()
    else {
        return None;
    };
    // A patch and the review thread that explains it often arrive as
    // separate queries. Either may have already packed its own records.
    let pr = pr.as_object_mut()?;
    let populated = |key: &str| {
        pr.get(key)
            .and_then(|v| v.as_array().or_else(|| v.get("rows")?.as_array()))
            .is_some_and(|rows| !rows.is_empty())
    };
    (populated("files") || DISCUSSION.iter().any(|(key, _)| populated(key))).then_some(pr)
}

#[cfg(test)]
mod tests;
