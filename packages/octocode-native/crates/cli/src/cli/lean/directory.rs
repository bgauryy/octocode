use serde_json::{Map, Value};
#[cfg(test)]
mod batch;

#[cfg(test)]
mod recursive;
#[cfg(test)]
mod tests;

/// The sole directory group's name can be recovered from path. The listed
/// `path` stays: a directory listing has one shape, with or without the
/// summary. Never flatten nested directories or infer the parent from its
/// children.
pub(super) fn project(data: &mut Map<String, Value>, query: &Value, complete: bool) {
    if data.contains_key("entries") {
        return;
    }
    flatten_group(data);
    if !data.contains_key("entries") && !data.contains_key("files") {
        return;
    }
    if !complete
        || query.get("cursor").is_some()
        || !data.contains_key("summary")
        || data.keys().any(|key| {
            !matches!(
                key.as_str(),
                "entries" | "files" | "path" | "ref" | "commitSha" | "summary"
            )
        })
    {
        return;
    }
    let Some([tree]) = query
        .get("queries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return;
    };
    if !tree.is_object()
        || tree.get("operation").is_some_and(|op| op != "tree")
        || ["rowOffset", "walkOffset", "materializeOffset"]
            .iter()
            .any(|key| tree.get(key).is_some())
    {
        return;
    }
    if tree.get("path") != data.get("path") && data.contains_key("files") {
        return;
    }
    remove_summary(data);
    if data.contains_key("files") && data.contains_key("summary") {
        return;
    }
    if let Some(pin) = data.get("commitSha")
        && pin.as_str().is_some_and(octocode_github::is_full_sha)
        && tree.get("ref") == Some(pin)
    {
        data.shift_remove("commitSha");
    }
}

fn remove_summary(data: &mut Map<String, Value>) {
    if !data.contains_key("summary") {
        return;
    }
    // Root and single-sibling listings arrive flat. Only project them when
    // the complete page independently accounts for every summary fact.
    if let Some(files) = data.get("files").and_then(Value::as_array) {
        if files.len() > 1 || files.first().is_some_and(Value::is_object) {
            if !summary_matches(&data["summary"], files.iter().flat_map(tree_entries)) {
                return;
            }
        } else if let Some(parent) = data.get("path") {
            let (Some(parent), [Value::String(path)]) = (parent.as_str(), files.as_slice()) else {
                return;
            };
            let Some(name) = path.strip_prefix(parent).and_then(|s| s.strip_prefix('/')) else {
                return;
            };
            if parent.is_empty() || !summary_matches(&data["summary"], std::iter::once(Some(name)))
            {
                return;
            }
            let name = name.to_owned();
            data.shift_remove("files");
            data.insert("entries".into(), Value::Array(vec![Value::String(name)]));
        } else if !summary_matches(&data["summary"], files.iter().map(Value::as_str)) {
            return;
        }
        data.shift_remove("summary");
    } else if let Some(entries) = data.get("entries").and_then(Value::as_array)
        && summary_matches(&data["summary"], entries.iter().map(Value::as_str))
    {
        data.shift_remove("summary");
    }
}

/// A paused walk can rely on commitSha as its only attribution. Share only
/// complete tree listings with their own files, in the usual shared.data
/// location. Inspect the sealed rows before moving anything.
pub(super) fn share_tree_commit(envelope: &mut Map<String, Value>) {
    let Some(rows) = envelope.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    let Some(pin) = rows.first().and_then(|r| r["data"]["commitSha"].as_str()) else {
        return;
    };
    if !octocode_github::is_full_sha(pin)
        || !rows.iter().enumerate().all(|(index, row)| {
            row.as_object().is_some_and(|m| m.len() == 2)
                && row["index"].as_u64() == Some(index as u64)
                && row["data"].as_object().is_some_and(|fields| {
                    fields.keys().all(|key| {
                        matches!(
                            key.as_str(),
                            "files" | "path" | "ref" | "commitSha" | "summary"
                        )
                    })
                })
                && row["data"]["commitSha"] == pin
                && row["data"]["files"].is_array()
        })
    {
        return;
    }
    let mut shared = Value::Null;
    for row in rows {
        if let Some(fields) = row["data"].as_object_mut() {
            if let Some(pin) = fields.shift_remove("commitSha") {
                shared["data"]["commitSha"] = pin;
            }
            flatten_group(fields);
            remove_summary(fields);
        }
    }
    envelope.insert("shared".into(), shared);
}

/// A group already carries an explicit parent, even on a partial page.
fn flatten_group(data: &mut Map<String, Value>) {
    let Some(parent) = data.get("path").and_then(Value::as_str) else {
        return;
    };
    let key = format!("{parent}/");
    let Some([group]) = data
        .get_mut("files")
        .and_then(Value::as_array_mut)
        .map(Vec::as_mut_slice)
    else {
        return;
    };
    if group.as_object().is_none_or(|o| o.len() != 1) || !group[&key].is_array() {
        return;
    }
    let items = group[&key].take();
    data.shift_remove("files");
    data.insert("entries".into(), items);
}

/// A recursive listing mixes singleton repository paths and sibling
/// groups. Borrow each entry directly. Invalid groups yield one non-string
/// that makes the summary proof fail, never an empty iterator.
fn tree_entries(row: &Value) -> impl Iterator<Item = Option<&str>> {
    let group = row
        .as_object()
        .filter(|members| members.len() == 1)
        .and_then(|members| members.iter().next())
        .filter(|(dir, _)| dir.len() > 1 && dir.ends_with('/'))
        .and_then(|(_, entries)| entries.as_array())
        .filter(|entries| !entries.is_empty());
    let rows = group.map_or(std::slice::from_ref(row), Vec::as_slice);
    rows.iter().map(move |item| {
        let text = item.as_str()?;
        if group.is_some() {
            return Some(text);
        }
        // A singleton may carry a parent prefix. Keep the final slash
        // naming a directory and never parse a symlink target as a path.
        if text.contains(" (link") {
            return None;
        }
        let name = octocode_runtime_base::response::groups::entry_name(text);
        let path = name.strip_suffix('/').unwrap_or(name);
        match path.rfind('/') {
            Some(at) => text.get(at + 1..),
            None => Some(text),
        }
    })
}

fn summary_matches<'a>(summary: &Value, entries: impl Iterator<Item = Option<&'a str>>) -> bool {
    let Some((files, dirs, bytes)) = totals(entries) else {
        return false;
    };
    summary.as_object().is_some_and(|o| o.len() == 3)
        && summary["fileCount"].as_u64() == Some(files)
        && summary["dirCount"].as_u64() == Some(dirs)
        && summary["bytes"].as_u64() == Some(bytes)
}

/// Only totals recoverable from the displayed entries. A folder's number is
/// a child count, not a size. An unsized file or link leaves the summary in place.
fn totals<'a>(entries: impl Iterator<Item = Option<&'a str>>) -> Option<(u64, u64, u64)> {
    let (mut files, mut dirs, mut bytes) = (0, 0, 0u64);
    for entry in entries {
        let text = entry?;
        if text.contains(" (link") {
            return None;
        }
        let (name, number) = match text.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
            Some((name, digits)) if digits.bytes().all(|b| b.is_ascii_digit()) => {
                (name, Some(digits.parse::<u64>().ok()?))
            }
            _ => (text, None),
        };
        let base = name.strip_suffix('/').unwrap_or(name);
        if base.is_empty() || base.contains('/') {
            return None;
        }
        if name.ends_with('/') {
            dirs += 1;
        } else {
            files += 1;
            bytes = bytes.checked_add(number?)?;
        }
    }
    (files != 0 || dirs != 0).then_some((files, dirs, bytes))
}

/// A complete, files-only local group is reversible from its input directory
/// and file count. Any extra evidence, including skipped paths, stays intact.
pub(super) fn local(data: &mut Map<String, Value>, query: &Value) {
    let Some([request]) = query
        .get("queries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return;
    };
    let Some(path) = request.get("path").and_then(Value::as_str) else {
        return;
    };
    if request["operation"] != "files"
        || request["entryType"] != "file"
        || request.get("rowOffset").is_some()
        || data.len() != 2
    {
        return;
    }
    let Some(Value::Object(summary)) = data.get("summary") else {
        return;
    };
    let Some([group]) = data
        .get("files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return;
    };
    let key = format!("{path}/");
    let Some(entries) = group.get(&key).and_then(Value::as_array) else {
        return;
    };
    if group.as_object().is_none_or(|object| object.len() != 1)
        || summary.len() != 2
        || summary.get("dirCount").and_then(Value::as_u64) != Some(0)
        || summary.get("fileCount").and_then(Value::as_u64) != u64::try_from(entries.len()).ok()
        || entries.is_empty()
        || !entries.iter().all(Value::is_string)
    {
        return;
    }
    if let Some(Value::Array(mut files)) = data.shift_remove("files") {
        let entries = files[0][&key].take();
        data.shift_remove("summary");
        data.insert("entries".into(), entries);
    }
}
