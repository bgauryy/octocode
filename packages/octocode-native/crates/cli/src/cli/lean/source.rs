//! Numbered reads keep the rows the CLI prints: every row states its own
//! source line, so an agent cites a line by its number and never counts.
//! Only reversible hit windows drop their `--` separators, as the jump in
//! absolute numbers states each gap; everything else stays verbatim.
use octocode_runtime_base::response::numbered::{GAP, Mark, numbered_row};
use serde_json::{Map, Value};

#[cfg(test)]
mod github_tests;
#[cfg(test)]
mod tests;

/// None excludes a selector. Otherwise remember only whether it requests
/// context so that a context row can never be mistaken for a plain hit.
fn context(read: &Value) -> Option<bool> {
    if read.get("view").is_some_and(|v| v != "content")
        || read["matchString"].as_array().is_none_or(Vec::is_empty)
        || read.get("block").is_some_and(|b| b != false)
    {
        return None;
    }
    let Some(lines) = read.get("contextLines") else {
        return Some(false);
    };
    let before = lines["before"].as_u64()?;
    let after = lines["after"].as_u64()?;
    Some(before != 0 || after != 0)
}

pub(super) fn mask(rows: &[Value]) -> Value {
    let mask: Vec<_> = rows
        .iter()
        .map(|row| {
            if row.get("readProgress").is_some() {
                Value::Null
            } else {
                Value::from(context(row))
            }
        })
        .collect();
    if mask.iter().any(Value::is_boolean) {
        Value::Array(mask)
    } else {
        Value::Null
    }
}

fn whole(data: &Map<String, Value>) -> bool {
    !["pagination", "partialReasons", "terminalLimit", "isPartial"]
        .iter()
        .any(|key| data.contains_key(*key))
}

fn complete_read(data: &Map<String, Value>) -> bool {
    whole(data)
        && !["coverage", "maskedSpans", "next", "scopes"]
            .iter()
            .any(|k| data.contains_key(*k))
}

pub(super) fn github(data: &mut Map<String, Value>, read: &Value, complete: bool) {
    if let Some(context) = context(read)
        && (!context || complete_read(data))
    {
        project(data, complete && whole(data), context);
    }
}

pub(super) fn group(data: &mut Map<String, Value>, read: &Value) {
    if let Some(context) = context(read)
        && (!context || complete_read(data))
    {
        project(data, false, context);
    }
}

/// Only shared source identity is safe to interpret independently of each row.
fn identity(shared: &Value) -> bool {
    shared.as_object().is_some_and(|fields| fields.len() == 1)
        && shared["data"].as_object().is_some_and(|data| {
            data.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "owner"
                        | "repo"
                        | "remote"
                        | "ref"
                        | "commitSha"
                        | "upstream"
                        | "worktree"
                        | "root"
                )
            })
        })
}

/// First prove an exact permutation of the query indices. Never use the
/// position in a response page to infer which selector produced a hit.
pub(super) fn batch(envelope: &mut Map<String, Value>, mask: &[Value], github: bool) {
    if envelope
        .keys()
        .any(|k| !matches!(k.as_str(), "results" | "shared" | "warnings" | "hints"))
        || envelope
            .get("shared")
            .is_some_and(|shared| !identity(shared))
    {
        return;
    }
    let Some(rows) = envelope.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    if rows.len() != mask.len() {
        return;
    }
    let mut eligible: Vec<_> = mask.iter().map(Some).collect();
    let mut targets = Vec::new();
    for row in rows {
        let Some(selected) = row["index"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|i| eligible.get_mut(i))
            .and_then(Option::take)
        else {
            return;
        };
        if let Some(context) = selected.as_bool()
            && row.as_object().is_some_and(|fields| fields.len() == 2)
            && let Some(data) = row.get_mut("data").and_then(Value::as_object_mut)
            && complete_read(data)
        {
            targets.push((data, context));
        }
    }
    for (data, context) in targets {
        project(data, github, context);
    }
}

/// Only a hit read separated into windows changes shape: its rows move to
/// `hits` without the `--` lines, and a complete GitHub read's hit index to
/// `scopes`. Every row keeps its own line number.
fn project(data: &mut Map<String, Value>, whole_github: bool, context: bool) {
    if [
        "hits",
        "startLine",
        "endLine",
        "contextLines",
        "rowPart",
        "continuesLine",
        "contentView",
        "selection",
        "sourceLineRanges",
        "view",
        "redacted",
        "minified",
    ]
    .iter()
    .any(|key| data.contains_key(*key))
        || data.get("pagination").is_some_and(|p| p["unit"] == "bytes")
    {
        return;
    }
    let Some(content) = data.get("content").and_then(Value::as_str) else {
        return;
    };
    // Keep the exact lead and its separator apart from the hit rows.
    let (preface, rows) = match content.split_once('\n') {
        Some(("[outline]" | "[outline: top level]" | "[hits]", _)) => {
            const SEPARATOR: &str = "\n--\n";
            let Some(end) = content.find(SEPARATOR) else {
                return;
            };
            content.split_at(end + SEPARATOR.len())
        }
        _ => ("", content),
    };
    if !rows.contains("\n--\n") {
        return;
    }
    // The field name carries the lead tag. Keep every scope verbatim.
    let scopes = preface
        .strip_prefix("[hits]\n")
        .and_then(|lead| lead.strip_suffix("\n--\n"))
        .filter(|s| whole_github && !s.is_empty() && !data.contains_key("scopes"));
    let lead = if scopes.is_some() { "" } else { preface };
    if let Some(hits) = sparse_hits(lead, rows, context) {
        if let Some(scopes) = scopes {
            data.insert("scopes".into(), Value::String(scopes.to_owned()));
        }
        data.shift_remove("content");
        data.insert("hits".into(), Value::String(hits));
    }
}

/// The inverse inserts GAP before each jump after the preface. A jump
/// without GAP can mean suppressed blank lines, so keep it verbatim.
fn sparse_hits(preface: &str, rows: &str, context: bool) -> Option<String> {
    let mut output = String::with_capacity(preface.len() + rows.len() - GAP.len());
    output.push_str(preface);
    let mut previous = 0;
    let mut gap = false;
    let mut window_hit = false;
    let mut saw_context = false;
    for line in rows.split_inclusive('\n') {
        if line == GAP {
            if !window_hit {
                return None;
            }
            window_hit = false;
            gap = true;
            continue;
        }
        let (number, selected) = line_parts(line)?;
        window_hit |= selected;
        saw_context |= !selected;
        if number <= previous || (previous != 0 && (number - previous > 1) != gap) {
            return None;
        }
        previous = number;
        gap = false;
        output.push_str(line);
    }
    (window_hit && saw_context == context).then_some(output)
}

/// A row's line and whether it is selected. An empty row or a context row
/// that reads as an `A-B:` symbol span is no hit row.
fn line_parts(line: &str) -> Option<(u64, bool)> {
    let row = numbered_row(line)?;
    let selected = row.mark == Mark::Selected;
    let body = row.text;
    if body.is_empty() {
        return None;
    }
    // A-B: is a symbol span. Never decode its end as source characters.
    if !selected
        && body
            .split_once(':')
            .is_some_and(|(end, _)| !end.is_empty() && end.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some((row.line, selected))
}
