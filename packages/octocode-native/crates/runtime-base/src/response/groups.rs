//! F2: path-only rows grouped by directory (`{dir, files}`), one shared
//! implementation and its pricer for every listing view. An entry's path is
//! `dir + "/" + name` (`.` names the listed root). The response publishes
//! every group, a listing's and a search view's alike, as a folder group
//! (`{"<dir>/": [entries]}`, [`folder_groups`]), the rule core states for
//! `LocalDirectoryGroupSchema` and its search views' folder groups, so no
//! field restates the folder a request named. Grouping changes what a page counts
//! (entries, not groups, and a page that continues a group repeats its
//! header), so a tool that cuts its own pages prices entries with [`costs`]
//! and groups the page it cut with [`groups`]. A view that may list its
//! rows either way groups them only where that is shorter ([`group_rows`]):
//! a flat or small listing stays flat, so no view grows.
use serde_json::{Map, Value, json};

/// How entries form groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// One group per directory, in the order each first appears: the order
    /// only names the entries (a walk, a path sort), so an entry whose
    /// directory the listing returns to joins that directory's group.
    Merged,
    /// Each run of adjacent entries of one directory is a group: the order
    /// is the answer (a size, line or time rank), so a directory the rank
    /// returns to opens a new group.
    Runs,
}

/// One listed entry: its directory as the response spells it, and its item
/// in the group (a name, or an object whose `name` names it beside its own
/// fields, such as a count).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub dir: String,
    pub item: Value,
}

/// The `{dir, files}` groups of `entries`, in `order`.
pub fn groups(entries: impl IntoIterator<Item = Entry>, order: Order) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut at = std::collections::HashMap::<String, usize>::new();
    for Entry { dir, item } in entries {
        let adjacent = out
            .len()
            .checked_sub(1)
            .filter(|&last| out[last]["dir"] == dir.as_str());
        let merged = (order == Order::Merged)
            .then(|| at.get(&dir).copied())
            .flatten();
        let index = match adjacent.or(merged) {
            Some(index) => index,
            None => {
                out.push(json!({"dir": dir, "files": []}));
                at.insert(dir, out.len() - 1);
                out.len() - 1
            }
        };
        if let Some(items) = out[index]["files"].as_array_mut() {
            items.push(item);
        }
    }
    out
}

/// Serialized chars one entry adds to a page: `entry` always, plus `header`
/// when it opens a group: it starts the page, or it does not `continue` the
/// entry before it (another directory). A page repeats the header of a
/// group it continues, so every page reads on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub entry: usize,
    pub header: usize,
    pub continues: bool,
}

/// Each entry's [`Cost`], from its directory as the response spells it and
/// the chars of its item.
pub fn costs<'a>(entries: impl IntoIterator<Item = (&'a str, usize)>) -> Vec<Cost> {
    let mut headers = std::collections::HashMap::<&str, usize>::new();
    let mut previous: Option<&str> = None;
    entries
        .into_iter()
        .map(|(dir, item)| {
            let header = *headers.entry(dir).or_insert_with(|| header_chars(dir));
            let cost = Cost {
                entry: item + 1,
                header,
                continues: previous == Some(dir),
            };
            previous = Some(dir);
            cost
        })
        .collect()
}

/// Chars a group's header takes: `{"dir":…,"files":[]}` and the comma
/// after it.
pub fn header_chars(dir: &str) -> usize {
    octocode_engine::json_size::utf16_units(&json!({"dir": dir, "files": []})).unwrap_or(0) + 1
}

/// The key of a published folder group (`{"<folder>/": [entries]}`): the
/// directory's row path and `/`, so an entry's path is the key and its name
/// joined as written.
#[must_use]
pub fn folder_key(dir: &str) -> String {
    if dir.ends_with('/') {
        dir.to_owned()
    } else {
        format!("{dir}/")
    }
}

/// Every `{dir, files}` group of a listing's or a search view's `files` (the
/// lists a tool's plan names, `hoistPlan.folders`), as the folder group the
/// response publishes (`{"<dir>/": files}`, entry path = folder + name);
/// strings and folder groups stay. Every tool names `dir` as a row path, so
/// the key is a path a next call takes with each name joined.
pub fn folder_groups(files: &mut [Value]) {
    for item in files {
        let Some(group) = item.as_object_mut() else {
            continue;
        };
        if group.len() != 2 {
            continue;
        }
        let (Some(Value::String(dir)), Some(Value::Array(_))) =
            (group.get("dir"), group.get("files"))
        else {
            continue;
        };
        let key = folder_key(dir);
        let entries = group.shift_remove("files").unwrap_or_default();
        let mut folder = Map::new();
        folder.insert(key, entries);
        *item = Value::Object(folder);
    }
}

/// Serialized chars a folder group's header adds to a page:
/// `{"<folder>/":[]}` and the comma after it.
pub fn folder_header_chars(dir: &str) -> usize {
    let mut group = Map::new();
    group.insert(folder_key(dir), json!([]));
    octocode_engine::json_size::utf16_units(&Value::Object(group)).unwrap_or(0) + 1
}

/// A group's directory and entries, in either form a reply holds it: the
/// `{dir, files}` group a tool emits, or the folder group the response
/// publishes (`{"<dir>/": [entries]}`, [`folder_groups`]).
#[must_use]
pub fn group_of(group: &Map<String, Value>) -> Option<(&str, &Vec<Value>)> {
    if let (Some(Value::String(dir)), Some(Value::Array(entries))) =
        (group.get("dir"), group.get("files"))
    {
        return Some((dir, entries));
    }
    let mut members = group.iter();
    match (members.next(), members.next()) {
        (Some((folder, Value::Array(entries))), None) => {
            let dir = folder.strip_suffix('/')?;
            Some((if dir.is_empty() { "/" } else { dir }, entries))
        }
        _ => None,
    }
}

/// The entries of a group in either form ([`group_of`]), to change in place.
fn group_entries_mut(group: &mut Map<String, Value>) -> Option<&mut Vec<Value>> {
    if group.contains_key("dir") {
        return group.get_mut("files").and_then(Value::as_array_mut);
    }
    if group.len() != 1 || !group.keys().all(|key| key.ends_with('/')) {
        return None;
    }
    group.values_mut().next().and_then(Value::as_array_mut)
}

/// A row path's group directory and entry name: the parent directory, or
/// `.` for a name at the root.
#[must_use]
pub fn split(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some((dir, name)) => (dir, name),
        None => (".", path),
    }
}

/// The path an entry names: `dir + "/" + name`, a root entry its name.
#[must_use]
pub fn path_of(dir: &str, name: &str) -> String {
    match dir {
        "." => name.to_owned(),
        "/" => format!("/{name}"),
        _ => format!("{dir}/{name}"),
    }
}

/// One listed entry: its `name`, `/` after a directory, then ` (<fields>)`
/// when it has `fields`. The fields never contain ` (`, so the last ` (` of an
/// entry ending in `)` opens them, whatever the name holds.
#[must_use]
pub fn entry_text(name: &str, is_dir: bool, fields: &[String]) -> String {
    let mut text = name.to_owned();
    if is_dir {
        text.push('/');
    }
    if !fields.is_empty() {
        text.push_str(&format!(" ({})", fields.join(", ")));
    }
    text
}

/// The inverse of [`entry_text`] for an entry that states fields: its name
/// (with the `/` of a directory) and the fields text, split at the last
/// ` (` of an entry ending in `)`. `None` for an entry without fields.
#[must_use]
pub fn entry_fields(entry: &str) -> Option<(&str, &str)> {
    entry.strip_suffix(')')?.rsplit_once(" (")
}

/// The name of a listing entry `<name>[/][ (<fields>)]`.
#[must_use]
pub fn entry_name(entry: &str) -> &str {
    entry_fields(entry).map_or(entry, |(name, _)| name)
}

/// What a read that was given a whole listing entry as its path says, once
/// the entry's own path (`bare`) is known to exist.
#[must_use]
pub fn listing_entry_note(bare: &str) -> String {
    format!(
        "This is a listing entry: its path is `{bare}`; the part in parentheses is its size, lines or date."
    )
}

/// `rows` (objects naming their `path`) as `{dir, files}` groups when that
/// is shorter than the rows, each form as the response publishes it: a row
/// with only its path becomes its name, a row with more fields `{name, …}`
/// with them, a directory with one row that row. `None` keeps the rows
/// flat: they are fewer than two, a row is not path-keyed, or the groups
/// would not be shorter.
pub fn group_rows(rows: &[Value], order: Order) -> Option<Vec<Value>> {
    if rows.len() < 2 {
        return None;
    }
    let entries = rows
        .iter()
        .map(|row| {
            let fields = row.as_object()?;
            let (dir, name) = split(fields.get("path")?.as_str()?);
            let rest = fields
                .iter()
                .filter(|(key, _)| key.as_str() != "path")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<Map<_, _>>();
            let item = if rest.is_empty() {
                json!(name)
            } else {
                let mut named = Map::new();
                named.insert("name".into(), json!(name));
                named.extend(rest);
                Value::Object(named)
            };
            Some(Entry {
                dir: dir.to_owned(),
                item,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    // A directory with one row states it as that row: a one-entry group is
    // longer than its row.
    let grouped = groups(entries, order)
        .into_iter()
        .map(|group| match group["files"].as_array().map(Vec::as_slice) {
            Some([item]) => {
                let dir = group["dir"].as_str().unwrap_or(".");
                let mut row = Map::new();
                match item {
                    Value::Object(fields) => {
                        let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
                        row.insert("path".into(), json!(path_of(dir, name)));
                        row.extend(
                            fields
                                .iter()
                                .filter(|(key, _)| key.as_str() != "name")
                                .map(|(key, value)| (key.clone(), value.clone())),
                        );
                    }
                    name => {
                        row.insert(
                            "path".into(),
                            json!(path_of(dir, name.as_str().unwrap_or(""))),
                        );
                    }
                }
                Value::Object(row)
            }
            _ => group,
        })
        .collect::<Vec<_>>();
    // Both forms as the response publishes them decide: entry strings where a
    // row states only what a string does ([`summary_strings`]), each group a
    // folder group ([`folder_groups`]).
    let published = |items: &[Value]| {
        let mut items = items.to_vec();
        summary_strings(&mut items);
        folder_groups(&mut items);
        octocode_engine::json_size::utf16_units(&items).unwrap_or(0)
    };
    (published(&grouped) < published(rows)).then_some(grouped)
}

/// The fields a count or files view's row states in its entry string, in
/// order: its count (the view names it: matches or lines; never both),
/// `terms A|B` (`termCounts`), `lines A|B` (`matchedLines`).
const SUMMARY_FIELDS: [&str; 4] = [
    "matchCount",
    "matchedLineCount",
    "termCounts",
    "matchedLines",
];

/// The fields text of a count or files view's row (`{path, …}` with
/// [`SUMMARY_FIELDS`] alone): `4`, `16, terms 10|9`, `lines 3|9`; `None` for
/// a row with any other field or with both counts.
fn summary_fields(row: &Map<String, Value>) -> Option<Vec<String>> {
    let numbers = |value: &Value| -> Option<String> {
        let items = value.as_array().filter(|items| !items.is_empty())?;
        items
            .iter()
            .map(|item| item.as_u64().map(|number| number.to_string()))
            .collect::<Option<Vec<_>>>()
            .map(|numbers| numbers.join("|"))
    };
    if row
        .keys()
        .any(|key| key != "path" && !SUMMARY_FIELDS.contains(&key.as_str()))
        || (row.contains_key("matchCount") && row.contains_key("matchedLineCount"))
    {
        return None;
    }
    let mut counts = Vec::new();
    for key in ["matchCount", "matchedLineCount"] {
        if let Some(count) = row.get(key) {
            counts.push(count.as_u64()?);
        }
    }
    let terms = match row.get("termCounts") {
        Some(terms) => Some(numbers(terms)?),
        None => None,
    };
    let lines = match row.get("matchedLines") {
        Some(lines) => Some(numbers(lines)?),
        None => None,
    };
    Some(summary_field_texts(
        &counts,
        terms.as_deref(),
        lines.as_deref(),
    ))
}

/// The fields text a summary entry states, in [`SUMMARY_FIELDS`] order: the
/// counts, `terms A|B`, `lines A|B` (each list already joined by `|`).
fn summary_field_texts(counts: &[u64], terms: Option<&str>, lines: Option<&str>) -> Vec<String> {
    counts
        .iter()
        .map(u64::to_string)
        .chain(terms.map(|terms| format!("terms {terms}")))
        .chain(lines.map(|lines| format!("lines {lines}")))
        .collect()
}

/// The entry string [`summary_strings`] writes for a count or files view's
/// row named `name` with its `count` and per-term counts (`termCounts`,
/// empty for none): what a cut prices such a row at before it publishes it.
#[must_use]
pub fn summary_entry(name: &str, count: Option<u64>, terms: &[u64]) -> String {
    let terms = (!terms.is_empty()).then(|| {
        terms
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join("|")
    });
    entry_text(
        name,
        false,
        &summary_field_texts(Vec::from_iter(count).as_slice(), terms.as_deref(), None),
    )
}

/// A count or files view's rows as entry strings, in place: each `files`
/// item `{path, …counts}` becomes `"<path>[ (<fields>)]"` and each group
/// entry `{name, …counts}` `"<name>[ (<fields>)]"` ([`summary_fields`]); a
/// row with a field no string states stays an object. The tool emits the
/// rows and their `{dir, files}` groups; the response stage writes the
/// strings at the lists the tool's plan names (`hoistPlan.summaries`), as it
/// writes hit and outline strings.
pub fn summary_strings(files: &mut [Value]) {
    let text = |row: &Map<String, Value>, key: &str| -> Option<String> {
        let name = row.get(key)?.as_str()?;
        let mut fields = row.clone();
        fields.shift_remove(key);
        fields.insert("path".into(), Value::from(name));
        Some(entry_text(name, false, &summary_fields(&fields)?))
    };
    for item in files.iter_mut() {
        let Some(row) = item.as_object_mut() else {
            continue;
        };
        if let Some(entries) = group_entries_mut(row) {
            for entry in entries {
                if let Some(written) = entry.as_object().and_then(|entry| text(entry, "name")) {
                    *entry = Value::from(written);
                }
            }
        } else if let Some(written) = text(row, "path") {
            *item = Value::from(written);
        }
    }
}

/// The rows [`summary_strings`] states, each `{path, …fields}` again:
/// what a reader rebuilds from an entry string and its group.
pub fn rows_of_summaries(listed: &[Value]) -> Vec<Value> {
    let row = |path: String, entry: &str| -> Value {
        let mut row = Map::new();
        let (name, fields) = entry_fields(entry).unwrap_or((entry, ""));
        row.insert("path".into(), json!(path_of_entry(&path, name)));
        for field in fields.split(", ").filter(|field| !field.is_empty()) {
            let list = |text: &str| -> Value {
                json!(
                    text.split('|')
                        .filter_map(|n| n.parse::<u64>().ok())
                        .collect::<Vec<_>>()
                )
            };
            if let Some(terms) = field.strip_prefix("terms ") {
                row.insert("termCounts".into(), list(terms));
            } else if let Some(lines) = field.strip_prefix("lines ") {
                row.insert("matchedLines".into(), list(lines));
            } else if let Ok(count) = field.parse::<u64>() {
                row.insert("matchCount".into(), json!(count));
            }
        }
        Value::Object(row)
    };
    let mut rows = Vec::new();
    for item in listed {
        match item {
            Value::String(entry) => rows.push(row(String::new(), entry)),
            Value::Object(group) => {
                let Some((dir, entries)) = group_of(group) else {
                    continue;
                };
                for entry in entries {
                    if let Some(entry) = entry.as_str() {
                        rows.push(row(dir.to_owned(), entry));
                    }
                }
            }
            _ => {}
        }
    }
    rows
}

/// A path from a group's `dir` (empty for a flat entry) and an entry name.
fn path_of_entry(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        path_of(dir, name)
    }
}

/// The rows `groups` lists (in either form, [`group_of`]), each with its
/// `path` again, in group order: what a reader rebuilds by `dir + "/" +
/// name`; a flat row beside the groups (a directory with one row) as it is.
pub fn rows_of(groups: &[Value]) -> Vec<Value> {
    groups
        .iter()
        .flat_map(|group| {
            if group.get("path").is_some() {
                return vec![group.clone()];
            }
            let (dir, entries) = group
                .as_object()
                .and_then(group_of)
                .map_or((".".to_owned(), Vec::new()), |(dir, entries)| {
                    (dir.to_owned(), entries.clone())
                });
            entries
                .into_iter()
                .map(move |item| match &item {
                    Value::String(name) => json!({"path": path_of(&dir, name)}),
                    Value::Object(fields) => {
                        let mut row = Map::new();
                        let name = fields.get("name").and_then(Value::as_str).unwrap_or("");
                        row.insert("path".into(), json!(path_of(&dir, name)));
                        row.extend(
                            fields
                                .iter()
                                .filter(|(key, _)| key.as_str() != "name")
                                .map(|(key, value)| (key.clone(), value.clone())),
                        );
                        Value::Object(row)
                    }
                    other => other.clone(),
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests;
