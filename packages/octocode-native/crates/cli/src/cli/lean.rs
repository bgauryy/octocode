//! Lean JSON for MCP and CLI --lean, applied only after admission, paging and the
//! output gate. Move owned values rather than cloning evidence. Only a
//! successful, unsplit row with no per-row metadata has an implicit index.
mod columns;
mod directory;
mod history;
mod matches;
mod preview;
mod source;
#[cfg(test)]
mod tests;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::security::Sanitized;
use serde_json::{Map, Value};

/// Singletons keep selected fields for folding. A bounded read batch keeps
/// only an eligibility mask indexed by the original query number.
pub(super) fn projection_query(tool: &str, input: &Value) -> Value {
    let Some(rows) = input.get("queries").and_then(Value::as_array) else {
        return Value::Null;
    };
    let id = ToolId::from_name(tool);
    let [row] = rows.as_slice() else {
        if let Some(tool @ (ToolId::GhGetFileContent | ToolId::LocalFetch)) = id
            && input.get("cursor").is_none()
            && octocode_runtime_base::contracts::batch_limit(tool).is_some_and(|n| rows.len() <= n)
        {
            return source::mask(rows);
        }
        return Value::Null;
    };
    let Some(row) = row.as_object() else {
        return Value::Null;
    };
    let keys: &[&str] = match id {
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
            &["view", "block", "matchString", "contextLines"]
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
            ToolId::GhGetFileContent | ToolId::LocalFetch => match continued {
                // Only the fresh request can furnish a batch eligibility mask.
                Some(saved) if !saved.is_object() => return,
                Some(saved) => saved,
                None => query,
            },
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
    if matches!(tool, ToolId::GhGetFileContent | ToolId::LocalFetch)
        && let Some(mask) = query.as_array()
    {
        source::batch(envelope, mask, tool == ToolId::GhGetFileContent);
        return;
    }
    // Row-local representations do not require a singleton. Never touch
    // error/empty rows, row metadata, calls, or the batch's shared facts.
    if let Some(rows) = envelope.get_mut("results").and_then(Value::as_array_mut) {
        let batch = rows.len() > 1;
        for row in rows {
            // A split row can carry a JSON pointer into the original record.
            if row.get("status").is_some() || row.get("rowPart").is_some() {
                continue;
            }
            let Some(fields) = row.get_mut("data").and_then(Value::as_object_mut) else {
                continue;
            };
            match tool {
                ToolId::LocalSearch | ToolId::LspSearch | ToolId::StructureSearch => {
                    matches::project(fields);
                }
                ToolId::Clasify => preview::project(fields),
                ToolId::GhSearchCode => paths(fields),
                ToolId::GhSearchHistory if batch => history::title_lists(fields),
                ToolId::GhGetHistoryItem => columns::history(fields),
                ToolId::SecurityCheck => columns::security(fields),
                ToolId::ArtifactSearch => columns::artifacts(fields),
                ToolId::GraphQuery => columns::project(fields, "rows"),
                _ => break,
            }
        }
    }
    if tool == ToolId::GhGetHistoryItem {
        columns::share_pull_request(envelope);
    }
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
            ToolId::GhGetFileContent | ToolId::LocalFetch => {
                if let Some(read) = plain_read(query) {
                    if tool == ToolId::GhGetFileContent {
                        source::github(fields, read, complete);
                    } else {
                        source::group(fields, read);
                    }
                }
            }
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
