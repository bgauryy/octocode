//! History text v1. Project explicit title and inventory selections on the sealed
//! reply. Unexpected shapes keep their ordinary outline. In particular a
//! split text is never decoded as a complete history line.
use super::follow::split_stated;
use super::printable::one_line;
use super::{Row, outline, tail};
use octocode_runtime_base::id::ToolId;
use serde_json::{Map, Value};

pub(super) fn project(
    tool: ToolId,
    row: &Map<String, Value>,
    query: &Value,
    request: &Value,
) -> Option<Row> {
    let asked = &query["queries"][0];
    let only = |field: &Value, value: &str| matches!(field.as_array().map(Vec::as_slice), Some([item]) if item == value);
    let inventory_only = |q: &Value| only(&q["sections"], "files") || only(&q["sections"], "hunks");
    // In a mixed batch a later summary can inherit the state or title
    // from this row. Keep its complete header in that case.
    let selected = match tool {
        ToolId::GhSearchHistory => {
            // Number is the mandatory identity even when omitted from fields.
            let fields = asked["fields"].as_array()?;
            fields.iter().any(|field| field == "title")
                && fields
                    .iter()
                    .all(|field| field == "number" || field == "title")
        }
        ToolId::GhGetHistoryItem => {
            inventory_only(asked) && request["queries"].as_array()?.iter().all(inventory_only)
        }
        _ => false,
    };
    if !selected
        || row.get("status").and_then(Value::as_str) == Some("error")
        || row
            .get("rowPart")
            .and_then(|part| part.get("text"))
            .is_some()
    {
        return None;
    }
    let data = row.get("data")?.as_object()?;
    let pulls = data.get("pullRequests")?.as_array()?;
    let mut body = match tool {
        ToolId::GhSearchHistory if !pulls.is_empty() => {
            pulls.iter().map(title).collect::<Option<Vec<_>>>()?
        }
        ToolId::GhGetHistoryItem if pulls.len() == 1 => {
            inventory(&pulls[0], only(&asked["sections"], "hunks"))?
        }
        _ => return None,
    };
    let (stated, shown) = split_stated(remaining(data, &["pullRequests"]));
    outline::object(&shown, "", &mut body);
    Some(tail(query, row, stated, Vec::new(), body))
}

/// Borrow the selected rows, cloning only metadata for the ordinary renderer.
fn remaining(fields: &Map<String, Value>, used: &[&str]) -> Map<String, Value> {
    fields
        .iter()
        .filter(|(key, _)| !used.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Only the head has positional slots. A title can itself contain ` - -: `.
fn title(pull: &Value) -> Option<String> {
    let (head, title) = pull.as_str()?.split_once(": ")?;
    let id = head.strip_suffix(" - -")?;
    if id.is_empty() || id.contains(char::is_whitespace) || id.starts_with('#') {
        return None;
    }
    Some(format!("{id}: {}", one_line(title)))
}

/// Keep the provider's inventory spelling, including absent counts, reason
/// tokens and both sides of a rename. Never infer the total from this page.
fn inventory(pull: &Value, hunks: bool) -> Option<Vec<String>> {
    let fields = pull.as_object()?;
    let number = fields.get("number")?.as_u64()?;
    let mut header = format!("PR {number}");
    for (key, label) in [
        ("headCommitSha", "head"),
        ("baseCommitSha", "base"),
        ("mergeCommitSha", "merge"),
    ] {
        if let Some(sha) = fields.get(key) {
            header.push_str(&format!(" {label} {}", one_line(sha.as_str()?)));
        }
    }
    if let Some(count) = fields.get("changedFileCount") {
        header.push_str(&format!(" changed {}", count.as_u64()?));
    }
    let files = fields.get("files")?.as_array()?;
    let mut body = Vec::with_capacity(files.len() + 1);
    body.push(header);
    if files.is_empty() {
        body.push("files: []".to_owned());
    }
    for file in files {
        match file {
            Value::String(line) => file_row(line, "", hunks, &mut body)?,
            Value::Object(group) if group.len() == 1 => {
                let (dir, entries) = group.iter().next()?;
                // A directory name must never introduce a trailer or batch row.
                if !dir.ends_with('/') || dir.starts_with(['#', ' ', '\t']) {
                    return None;
                }
                body.push(dir.clone());
                for entry in entries.as_array()? {
                    file_row(entry.as_str()?, "  ", hunks, &mut body)?;
                }
            }
            _ => return None,
        }
    }
    let extra = remaining(
        fields,
        &[
            "number",
            "headCommitSha",
            "baseCommitSha",
            "mergeCommitSha",
            "changedFileCount",
            "files",
            "title",
            "author",
            "state",
            "mergedAt",
        ],
    );
    outline::object(&extra, "", &mut body);
    Some(body)
}

/// Only the provider's hunk headers may open new lines below a file.
fn file_row(row: &str, indent: &str, hunks: bool, body: &mut Vec<String>) -> Option<()> {
    let mut lines = row.split('\n');
    let file = lines.next()?;
    if !matches!(
        file.split_once(' ')?.0,
        "A" | "D" | "M" | "R" | "C" | "T" | "U"
    ) {
        return None;
    }
    body.push(format!("{indent}{}", one_line(file)));
    for header in lines {
        if !hunks || !header.starts_with("@@") {
            return None;
        }
        body.push(format!("{indent}  {}", one_line(header)));
    }
    Some(())
}
