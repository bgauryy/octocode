//! A listing row as the response names it: every entry a row path, the
//! path every local tool takes unchanged (from the workspace, or from the
//! row's `root` outside it: `response::paths::shown_paths`). The tool emits
//! `{dir, files}` groups and flat entries named like row paths;
//! [`named_rows`] publishes each group in the one listing form: the root's
//! own entries (`dir` `.`) are their names, a directory's lone entry its row
//! path, and a directory with several entries one folder group
//! `{"<dir>/": [entries]}` whose key is its row path and `/`, so an entry's
//! path is the folder and its name joined as written. No entry is named
//! from the row's `path`, so the row states none; skipped paths are row
//! paths too.
use serde_json::{Value, json};

/// Whether `dir` names the root the row's paths are named from.
fn is_root(dir: &str) -> bool {
    matches!(dir, "" | ".")
}

/// `data`'s `files` in the published listing form (module docs): each root
/// entry and each lone entry its row path, each other group a folder group;
/// the row's `path` left out.
pub fn named_rows(data: &mut Value) {
    if let Some(row) = data.as_object_mut()
        && row.contains_key("files")
    {
        row.shift_remove("path");
    }
    let Some(files) = data.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    let mut named = Vec::with_capacity(files.len());
    for item in files.drain(..) {
        let Value::Object(mut group) = item else {
            named.push(item);
            continue;
        };
        let dir = group.get("dir").and_then(Value::as_str).map(str::to_owned);
        let lone = match group
            .get("files")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
        {
            Some([Value::String(entry)]) => Some(entry.clone()),
            _ => None,
        };
        match (dir, lone, group.get_mut("files")) {
            (Some(dir), _, Some(Value::Array(entries))) if is_root(&dir) => named.append(entries),
            (Some(dir), Some(entry), _) => named.push(json!(format!("{dir}/{entry}"))),
            (Some(dir), None, Some(entries)) => {
                let entries = std::mem::take(entries);
                let mut folder = serde_json::Map::new();
                folder.insert(
                    octocode_runtime_base::response::groups::folder_key(&dir),
                    entries,
                );
                named.push(Value::Object(folder));
            }
            _ => named.push(Value::Object(group)),
        }
    }
    *files = named;
}

/// Response chars `page` (the tool's row for one listing page) takes once
/// the dispatcher shows its paths and checkout
/// (`response::paths::shown_paths`) and names its entries ([`named_rows`]),
/// as the response publishes it
/// (`response::read_share::published_row_chars`): the one measure a page is
/// fitted to its window with. `asked` is the query the page answers.
pub(super) fn published_chars(
    page: &Value,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    asked: &Value,
) -> usize {
    let mut row = page.clone();
    octocode_runtime_base::response::paths::shown_paths(false, &mut row, paths, asked);
    named_rows(&mut row);
    octocode_runtime_base::response::read_share::published_row_chars(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &row,
    )
}

#[cfg(test)]
mod tests;
