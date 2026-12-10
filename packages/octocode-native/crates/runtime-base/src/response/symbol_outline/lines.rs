//! Q5: the outline as line-first strings, one per declaration, so a page of
//! symbols reads like numbered source lines and every reader names a
//! declaration by its line (clasify's `path:line` unit, the gutter of a
//! numbered line). [`outline_lines`] writes them from the public rows
//! ([`super::declaration_rows`]); [`outline_row`] and [`rows_of_lines`] read
//! them back, so every field round-trips.
//!
//! One string: `"<line>:<indent><kind> <symbolName>[ (<tags>)]"`, or
//! `"<line>-<end>:…"` for a declaration over several lines (its `endLine`),
//! the span form every outline row states, its gutter written and read by
//! the one outline-row writer and reader
//! ([`crate::response::numbered::push_span`],
//! [`crate::response::numbered::span_row`]). An `endLine` equal to the line
//! states nothing more and is left out. The
//! indent is two spaces per nesting depth (a member follows its parent one
//! depth deeper); `kind` is `-` when a row has none. The tags, in this order
//! and as they apply, joined by `, `:
//! - `end N` (only an `endLine` before the line, which no span states),
//!   `doc N`, `start N`, `col N`: `endLine`, `docStartLine`, `startLine`,
//!   `column`;
//! - `members N`: `membersUnlisted`, the declarations below a row at an
//!   outline's `maxDepth` that its page does not list;
//! - `exported`; `as A|B`: each `exportedAs` name;
//! - `parent NAME at N` (`parent NAME` without a `parentLine`): a member
//!   listed outside its parent;
//! - `path P`;
//! - `at L:C|L:C`: `sites`, a call row's call sites (a line alone when it
//!   states no column), and `through NAME at [PATH:]N`, the one declaration
//!   every site dispatches through;
//! - `via NAME at [PATH:]N`: `via`, the parent a deeper call edge hangs
//!   from;
//! - `source S`: `source`, how a row outside the server's answer was found;
//! - `test F`: a `testIdentity` that states only its framework;
//! - `more {…}`: every other field, compact JSON, always last.
use serde_json::{Map, Value};

/// The tag words, in the order a string states them.
const TAGS: [&str; 15] = [
    "end", "doc", "start", "col", "members", "exported", "as", "parent", "path", "at", "through",
    "via", "source", "test", "more",
];

/// The fields a string states outside `more`.
const STATED: [&str; 18] = [
    "line",
    "kind",
    "symbolName",
    "members",
    "endLine",
    "docStartLine",
    "startLine",
    "column",
    "membersUnlisted",
    "exported",
    "exportedAs",
    "parent",
    "parentLine",
    "path",
    "sites",
    "via",
    "source",
    "testIdentity",
];

/// Each declaration of public outline `rows` as one line-first string, its
/// members after it (module docs).
pub fn outline_lines(rows: &[Value]) -> Vec<String> {
    fn walk(rows: &[Value], depth: usize, out: &mut Vec<String>) {
        for row in rows {
            let Some(fields) = row.as_object() else {
                continue;
            };
            out.push(outline_line(fields, depth));
            if let Some(Value::Array(members)) = fields.get("members") {
                walk(members, depth + 1, out);
            }
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    walk(rows, 0, &mut out);
    out
}

fn outline_line(fields: &Map<String, Value>, depth: usize) -> String {
    let number = |key: &str| fields.get(key).and_then(Value::as_u64);
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let mut tags = Vec::new();
    let mut more = Map::new();
    let start = number("line");
    // The span states an end after the line; an end on the line states
    // nothing; an end before it (no span can state one) stays a tag.
    let span_end = match (start, number("endLine")) {
        (Some(start), Some(end)) if end >= start => Some(end),
        (_, Some(end)) => {
            tags.push(format!("end {end}"));
            None
        }
        (_, None) => {
            keep(fields, "endLine", &mut more);
            None
        }
    };
    for (tag, key) in [
        ("doc", "docStartLine"),
        ("start", "startLine"),
        ("col", "column"),
        ("members", "membersUnlisted"),
    ] {
        match number(key) {
            Some(value) => tags.push(format!("{tag} {value}")),
            None => keep(fields, key, &mut more),
        }
    }
    match fields.get("exported") {
        Some(Value::Bool(true)) => tags.push("exported".to_owned()),
        _ => keep(fields, "exported", &mut more),
    }
    match fields
        .get("exportedAs")
        .and_then(Value::as_array)
        .and_then(|names| {
            names
                .iter()
                .map(|name| name.as_str().filter(|name| !name.contains('|')))
                .collect::<Option<Vec<_>>>()
                .filter(|names| !names.is_empty())
        }) {
        Some(names) => tags.push(format!("as {}", names.join("|"))),
        None => keep(fields, "exportedAs", &mut more),
    }
    match (text("parent"), fields.get("parentLine")) {
        (Some(parent), Some(line)) if line.is_u64() => {
            tags.push(format!("parent {parent} at {line}"));
        }
        (Some(parent), None) => tags.push(format!("parent {parent}")),
        _ => {
            keep(fields, "parent", &mut more);
            keep(fields, "parentLine", &mut more);
        }
    }
    match text("path") {
        Some(path) => tags.push(format!("path {path}")),
        None => keep(fields, "path", &mut more),
    }
    match fields.get("sites").and_then(super::tags::call_sites_text) {
        Some((positions, through)) => {
            tags.push(format!("at {positions}"));
            if let Some(through) = through {
                tags.push(format!("through {through}"));
            }
        }
        None => keep(fields, "sites", &mut more),
    }
    match fields.get("via").and_then(super::tags::place_text) {
        Some(via) => tags.push(format!("via {via}")),
        None => keep(fields, "via", &mut more),
    }
    match text("source").filter(|source| super::tags::plain_word(source)) {
        Some(source) => tags.push(format!("source {source}")),
        None => keep(fields, "source", &mut more),
    }
    match fields.get("testIdentity") {
        Some(Value::Object(test))
            if test.len() == 1
                && test
                    .get("framework")
                    .and_then(Value::as_str)
                    .is_some_and(|framework| !framework.contains([' ', ',', ')'])) =>
        {
            tags.push(format!("test {}", test["framework"].as_str().unwrap_or("")));
        }
        _ => keep(fields, "testIdentity", &mut more),
    }
    for (key, value) in fields {
        if !STATED.contains(&key.as_str()) {
            more.insert(key.clone(), value.clone());
        }
    }
    if !more.is_empty() {
        tags.push(format!("more {}", Value::Object(more)));
    }
    let line = fields
        .get("line")
        .map_or_else(String::new, ToString::to_string);
    let kind = text("kind").unwrap_or("-");
    let name = text("symbolName").unwrap_or("");
    let indent = "  ".repeat(depth);
    let body = match (tags.is_empty(), name.is_empty()) {
        // A nameless declaration states its kind alone.
        (true, true) => format!("{indent}{kind}"),
        (true, false) => format!("{indent}{kind} {name}"),
        // A nameless declaration leaves no empty name slot.
        (false, true) => format!("{indent}{kind} ({})", tags.join(", ")),
        (false, false) => format!("{indent}{kind} {name} ({})", tags.join(", ")),
    };
    let mut text = String::with_capacity(line.len() + 1 + body.len());
    match (start, span_end) {
        (Some(start), Some(end)) => {
            crate::response::numbered::push_span(&mut text, start, end, &body);
        }
        _ => crate::response::numbered::push_numbered(&mut text, line, &body),
    }
    text
}

/// Keeps `key` of `fields` (a value its tag cannot state) for `more`.
fn keep(fields: &Map<String, Value>, key: &str, more: &mut Map<String, Value>) {
    if let Some(value) = fields.get(key) {
        more.insert(key.to_owned(), value.clone());
    }
}

/// The row an [`outline_lines`] string states, without members, and its
/// nesting depth; `None` for a string that is not one.
pub fn outline_row(text: &str) -> Option<(usize, Value)> {
    let (line, end, rest) = crate::response::numbered::span_row(text)?;
    let body = rest.trim_start_matches(' ');
    let indent = rest.len() - body.len();
    if indent % 2 != 0 {
        return None;
    }
    // A nameless, untagged declaration is its kind alone.
    let (kind, rest) = body.split_once(' ').unwrap_or((body, ""));
    if kind.is_empty() {
        return None;
    }
    let (name, tags) = split_tags(rest);
    let mut through = None;
    let mut row = Map::new();
    row.insert("symbolName".into(), Value::from(name));
    if kind != "-" {
        row.insert("kind".into(), Value::from(kind));
    }
    row.insert("line".into(), Value::from(line));
    if let Some(end) = end {
        row.insert("endLine".into(), Value::from(end));
    }
    for tag in tags {
        let (word, value) = tag.split_once(' ').unwrap_or((tag, ""));
        let number = || value.parse::<u64>().ok().map(Value::from);
        match word {
            // A span states the end; a tag states only one before the line.
            "end" if end.is_none() => {
                row.insert("endLine".into(), number()?);
            }
            "doc" => {
                row.insert("docStartLine".into(), number()?);
            }
            "start" => {
                row.insert("startLine".into(), number()?);
            }
            "col" => {
                row.insert("column".into(), number()?);
            }
            "members" => {
                row.insert("membersUnlisted".into(), number()?);
            }
            "exported" => {
                row.insert("exported".into(), Value::Bool(true));
            }
            "as" => {
                let names = value.split('|').map(Value::from).collect();
                row.insert("exportedAs".into(), Value::Array(names));
            }
            "parent" => match value
                .rsplit_once(" at ")
                .and_then(|(parent, at)| Some((parent, at.parse::<u64>().ok()?)))
            {
                Some((parent, at)) => {
                    row.insert("parent".into(), Value::from(parent));
                    row.insert("parentLine".into(), Value::from(at));
                }
                None => {
                    row.insert("parent".into(), Value::from(value));
                }
            },
            "path" => {
                row.insert("path".into(), Value::from(value));
            }
            "at" => {
                row.insert("sites".into(), super::tags::positions_of(value)?);
            }
            "through" => through = Some(super::tags::place_of(value)?),
            "via" => {
                row.insert("via".into(), super::tags::place_of(value)?);
            }
            "source" => {
                row.insert("source".into(), Value::from(value));
            }
            "test" => {
                row.insert(
                    "testIdentity".into(),
                    serde_json::json!({"framework": value}),
                );
            }
            "more" => {
                let Value::Object(more) = serde_json::from_str(value).ok()? else {
                    return None;
                };
                row.extend(more);
            }
            _ => return None,
        }
    }
    // A call row's shared `through` belongs to each of its sites.
    if let Some(through) = through {
        for site in row.get_mut("sites")?.as_array_mut()? {
            site.as_object_mut()?
                .insert("through".into(), through.clone());
        }
    }
    Some((indent / 2, Value::Object(row)))
}

/// A string's name and its tags: the last ` (` whose group, up to the `)`
/// that ends the string, reads as tags opens them; otherwise the rest is
/// all name (a name may hold ` (` itself).
fn split_tags(rest: &str) -> (&str, Vec<&str>) {
    let Some(inner) = rest.strip_suffix(')') else {
        return (rest, Vec::new());
    };
    let opens = inner
        .match_indices(" (")
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    for at in opens.into_iter().rev() {
        // ` (` is ASCII, so both edges are character boundaries.
        if let (Some(name), Some(tags)) = (rest.get(..at), inner.get(at + 2..).and_then(tags_of)) {
            return (name, tags);
        }
    }
    // A nameless declaration: its tag group follows the kind directly.
    if let Some(tags) = inner.strip_prefix('(').and_then(tags_of) {
        return ("", tags);
    }
    (rest, Vec::new())
}

/// Whether `text` starts with a tag word, alone or before its value.
fn opens_tag(text: &str) -> bool {
    TAGS.iter().any(|word| {
        text.strip_prefix(word).is_some_and(|after| {
            after.is_empty() || after.starts_with(' ') || after.starts_with(',')
        })
    })
}

/// A group's tags: it is split before each `, ` that opens a tag word, and
/// `more` takes the rest. `None` when the group opens no tag.
fn tags_of(group: &str) -> Option<Vec<&str>> {
    if !opens_tag(group) {
        return None;
    }
    let mut tags = Vec::new();
    let mut tag = group;
    // The `, ` before each tag word ends the tag before it; `more` holds the
    // rest whole (its JSON may hold `, `).
    while !tag.starts_with("more ") {
        let split = tag.match_indices(", ").find_map(|(at, _)| {
            let next = tag.get(at + 2..)?;
            opens_tag(next).then_some((tag.get(..at)?, next))
        });
        let Some((own, next)) = split else {
            break;
        };
        tags.push(own);
        tag = next;
    }
    tags.push(tag);
    Some(tags)
}

/// The nested public rows `lines` ([`outline_lines`]) state: each string's
/// row, a deeper string a member of the nearest shallower one before it.
/// `None` when a string is not an outline line or nests too deep.
pub fn rows_of_lines(lines: &[Value]) -> Option<Vec<Value>> {
    fn attach(rows: &mut Vec<Value>, depth: usize, row: Value) -> Option<()> {
        if depth == 0 {
            rows.push(row);
            return Some(());
        }
        let parent = rows.last_mut()?;
        let members = parent
            .as_object_mut()?
            .entry("members")
            .or_insert_with(|| Value::Array(Vec::new()));
        attach(members.as_array_mut()?, depth - 1, row)
    }
    let mut rows = Vec::new();
    for line in lines {
        let (depth, row) = outline_row(line.as_str()?)?;
        attach(&mut rows, depth, row)?;
    }
    Some(rows)
}

#[cfg(test)]
mod tests;
