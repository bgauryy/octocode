//! A listing row as the response names it: every entry from the listed
//! `path`, stated once. The tool emits each group's `dir` and each flat entry
//! named like a row path (what the dispatcher reads the row's checkout from
//! and shows outside the workspace); [`named_from_path`] then names them from
//! `path`: a directory with several entries on the page stays a `{dir, files}`
//! group with `dir` relative to `path`, the listed path's own entries and a
//! directory's lone entry become strings, so `path + "/" + entry` (and
//! `path + "/" + dir + "/" + name`) rebuilds each row path.
use serde_json::{Value, json};

/// The listed path's spelling the row's entries are named under: `path`,
/// or, where `path` repeats an absolute request outside the workspace
/// (`response::paths::shown_paths` keeps it as asked), the same path from
/// the row's `root` as its entries name it.
fn base(data: &Value) -> Option<String> {
    let path = data.get("path")?.as_str()?;
    let from_root = data
        .get("root")
        .and_then(Value::as_str)
        .and_then(|root| std::path::Path::new(path).strip_prefix(root).ok())
        .map(|relative| {
            let relative = octocode_engine::text::slash_path(relative);
            if relative.is_empty() {
                ".".to_owned()
            } else {
                relative
            }
        });
    Some(from_root.unwrap_or_else(|| path.to_owned()))
}

/// `name` (a row path, or an entry text starting with one) named from
/// `base`: `""` for `base` itself; `None` when it lies elsewhere.
fn from_base<'a>(base: &str, name: &'a str) -> Option<&'a str> {
    match base {
        "." if name == "." => Some(""),
        "." => Some(name),
        _ if name == base => Some(""),
        _ => name.strip_prefix(base)?.strip_prefix('/'),
    }
}

/// Names `data`'s `files` from its `path` (module docs). A row without
/// `path`, or an entry outside it, keeps its spelling.
pub fn named_from_path(data: &mut Value) {
    let Some(base) = base(data) else {
        return;
    };
    let Some(files) = data.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    let mut named = Vec::with_capacity(files.len());
    for item in files.drain(..) {
        match item {
            Value::String(entry) => named.push(json!(
                from_base(&base, &entry).map_or(entry.as_str(), |own| own)
            )),
            Value::Object(mut group) => {
                let dir = group
                    .get("dir")
                    .and_then(Value::as_str)
                    .and_then(|dir| from_base(&base, dir).map(str::to_owned));
                let (Some(dir), Some(Value::Array(entries))) = (dir, group.get_mut("files")) else {
                    named.push(Value::Object(group));
                    continue;
                };
                if dir.is_empty() {
                    named.append(entries);
                } else if let [Value::String(entry)] = entries.as_slice() {
                    named.push(json!(format!("{dir}/{entry}")));
                } else {
                    group.insert("dir".to_owned(), json!(dir));
                    named.push(Value::Object(group));
                }
            }
            other => named.push(other),
        }
    }
    *files = named;
}

/// Response chars `page` (the tool's row for one listing page) takes once
/// the dispatcher shows its paths and checkout
/// (`response::paths::shown_paths`) and names its entries from `path`
/// ([`named_from_path`]), as the response publishes it
/// (`response::read_share::published_row_chars`): the one measure a page is
/// fitted to its window with. `asked` is the query the page answers.
pub(super) fn published_chars(
    page: &Value,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    asked: &Value,
) -> usize {
    let mut row = page.clone();
    octocode_runtime_base::response::paths::shown_paths(false, &mut row, paths, asked);
    named_from_path(&mut row);
    octocode_runtime_base::response::read_share::published_row_chars(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &row,
    )
}

#[cfg(test)]
mod tests;
