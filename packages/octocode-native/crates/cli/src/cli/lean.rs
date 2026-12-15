//! Lean JSON for MCP and CLI --lean, applied only after admission, paging and the
//! output gate. Move owned values rather than cloning evidence. Only a
//! successful, unsplit row with no per-row metadata has an implicit index.
mod columns;
mod directory;
mod history;
mod source;
#[cfg(test)]
mod tests;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::security::Sanitized;
use serde_json::{Map, Value};

/// Only the first and sole row can be folded. Keep just the inputs needed
/// to prove a projection, even when the caller submitted a large batch.
pub(super) fn projection_query(tool: &str, input: &Value) -> Value {
    let Some([row]) = input
        .get("queries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Value::Null;
    };
    let Some(row) = row.as_object() else {
        return Value::Null;
    };
    let keys: &[&str] = match ToolId::from_name(tool) {
        Some(ToolId::GhStructure) => &[
            "path",
            "ref",
            "operation",
            "rowOffset",
            "walkOffset",
            "materializeOffset",
        ],
        Some(ToolId::StructureSearch) => &["operation", "entryType", "path", "rowOffset"],
        Some(ToolId::GhGetFileContent | ToolId::LocalFetch) => {
            &["view", "block", "matchString", "contextLines", "ranges"]
        }
        _ => return Value::Null,
    };
    let mut read = Map::new();
    for &key in keys {
        if let Some(v) = row.get(key) {
            // Only the presence of a valid pattern list affects the reply.
            // Avoid retaining search terms while the tool is running.
            let value = if key == "matchString" && v.as_array().is_some_and(|a| !a.is_empty()) {
                Value::Array(vec![Value::Null])
            } else {
                v.clone()
            };
            read.insert(key.to_owned(), value);
        }
    }
    let mut query = Map::new();
    query.insert("queries".into(), Value::Array(vec![Value::Object(read)]));
    Value::Object(query)
}

pub(super) fn project(
    tool: &str,
    query: &Value,
    continued: Option<&Value>,
    sealed: &mut Sanitized,
) {
    if let Some(id) = ToolId::from_name(tool) {
        // Only reads use a saved selector to interpret numbered text.
        // A cursor does not expose the previous directory or SHA.
        let query = match id {
            ToolId::GhGetFileContent | ToolId::LocalFetch => continued.unwrap_or(query),
            _ => query,
        };
        sealed.edit(|reply| reshape(id, reply, query));
    }
}

// An outline may itself look like consecutive numbered lines. The view
// isn't always echoed in the result, so require the original read.
fn plain_read(query: &Value) -> Option<&Value> {
    let Some([read]) = query
        .get("queries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return None;
    };
    (read.is_object() && read.get("view").is_none_or(|v| v == "content")).then_some(read)
}

fn reshape(tool: ToolId, reply: &mut Value, query: &Value) {
    let Some(envelope) = reply.as_object_mut() else {
        return;
    };
    if envelope
        .keys()
        .any(|k| !matches!(k.as_str(), "results" | "next" | "warnings" | "hints"))
    {
        return;
    }
    let complete = envelope.len() == 1;
    if tool == ToolId::GhStructure
        && complete
        && envelope
            .get("results")
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.len() > 1)
    {
        directory::share_tree_commit(envelope);
        return;
    }
    let Some([row]) = envelope
        .get_mut("results")
        .and_then(Value::as_array_mut)
        .map(Vec::as_mut_slice)
    else {
        return;
    };
    if row.as_object().is_none_or(|o| o.len() != 2)
        || row["index"].as_u64() != Some(0)
        || !row["data"].is_object()
    {
        return;
    }
    let mut data = row["data"].take();
    if let Some(fields) = data.as_object_mut() {
        match tool {
            ToolId::GhSearchCode => paths(fields),
            ToolId::GhGetFileContent | ToolId::LocalFetch => {
                if let Some(read) = plain_read(query) {
                    if tool == ToolId::GhGetFileContent {
                        source::github(fields, read, complete);
                    } else {
                        source::group(fields, read);
                    }
                }
            }
            ToolId::GraphQuery => columns::project(fields, "rows"),
            ToolId::StructureSearch if complete => directory::local(fields, query),
            ToolId::GhSearchHistory => history::project(fields),
            ToolId::GhStructure => directory::project(fields, query, complete),
            _ => {}
        }
    }
    envelope.shift_remove("results");
    envelope.shift_insert(0, "data".into(), data);
}

/// A pure path projection. One declaration, location or extra attribute
/// anywhere keeps the original records for the whole page.
fn paths(data: &mut Map<String, Value>) {
    if data.contains_key("paths") {
        return;
    }
    let Some(files) = data.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    if files.is_empty()
        || !files
            .iter()
            .all(|f| f.as_object().is_some_and(|o| o.len() == 1) && f["path"].is_string())
    {
        return;
    }
    for item in files {
        *item = item["path"].take();
    }
    if let Some(items) = data.shift_remove("files") {
        data.insert("paths".into(), items);
    }
}
