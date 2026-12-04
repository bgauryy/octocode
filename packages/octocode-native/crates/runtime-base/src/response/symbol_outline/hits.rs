//! A search hit as one line-first string, in the grammar of the declaration
//! rows ([`super::outline_lines`]): `"<line>\t<value>[ (<tags>)]"`, its
//! gutter written by the one numbered-row writer
//! ([`crate::response::numbered::push_numbered`]), so a hit reads like the
//! numbered source line it is. The tags, in this order and as they apply,
//! joined by `, `:
//! - `in N` (`in N|M`, one per `matchedLines` entry): `enclosing`;
//! - `declares N` (`declares N|M`): `declaration`;
//! - `end N`, `col N`, `count N`: `endLine`, `column`, `count`;
//! - `lines A|B`: `matchedLines`;
//! - `more {…}`: every other field, compact JSON, always last.
//!
//! A hit without `value` (a span equal to the request's one term) puts its
//! tags right after the gutter: `"<line>\t(<tags>)"`. [`hit_text`] writes a
//! row only when [`hit_row`] reads it back whole; any other row stays an
//! object, so every field round-trips and a reader of rows takes both
//! ([`hit_rows`]).
use crate::response::numbered::{SEPARATOR, push_numbered};
use serde_json::{Map, Value};

/// The tag words, in the order a string states them.
const TAGS: [&str; 7] = ["in", "declares", "end", "col", "count", "lines", "more"];

/// Each tag word and the row field it states, `more` aside.
const FIELDS: [(&str, &str); 6] = [
    ("in", "enclosing"),
    ("declares", "declaration"),
    ("end", "endLine"),
    ("col", "column"),
    ("count", "count"),
    ("lines", "matchedLines"),
];

/// `row` (a hit object with a `line`) as its string, or `None` when the
/// string would not read back as `row`: it then stays an object.
#[must_use]
pub fn hit_text(row: &Value) -> Option<String> {
    let fields = row.as_object()?;
    let line = fields.get("line")?.as_u64()?;
    let value = match fields.get("value") {
        Some(value) => Some(value.as_str()?),
        None => None,
    };
    let mut tags = Vec::new();
    for (word, key) in FIELDS {
        if let Some(stated) = fields.get(key) {
            tags.push(format!("{word} {}", numbers(stated)?));
        }
    }
    let more = fields
        .iter()
        .filter(|(key, _)| {
            !matches!(key.as_str(), "line" | "value")
                && !FIELDS.iter().any(|(_, field)| field == key)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>();
    if !more.is_empty() {
        tags.push(format!("more {}", Value::Object(more)));
    }
    let mut body = value.unwrap_or_default().to_owned();
    if !tags.is_empty() {
        if value.is_some() {
            body.push(' ');
        }
        body.push_str(&format!("({})", tags.join(", ")));
    }
    let mut text = String::new();
    push_numbered(&mut text, line, &body);
    (hit_row(&text).as_ref() == Some(row)).then_some(text)
}

/// A tag's number, or its numbers joined by `|`.
fn numbers(value: &Value) -> Option<String> {
    match value {
        Value::Number(number) => Some(number.as_u64()?.to_string()),
        Value::Array(items) if !items.is_empty() => items
            .iter()
            .map(|item| item.as_u64().map(|number| number.to_string()))
            .collect::<Option<Vec<_>>>()
            .map(|numbers| numbers.join("|")),
        _ => None,
    }
}

/// The hit row a [`hit_text`] string states; `None` for a string that is
/// not one.
#[must_use]
pub fn hit_row(text: &str) -> Option<Value> {
    let (line, rest) = text.split_once(SEPARATOR)?;
    let line: u64 = line.parse().ok()?;
    let (value, tags) = match rest
        .strip_prefix('(')
        .and_then(|inner| inner.strip_suffix(')'))
        .and_then(tags_of)
    {
        Some(tags) => (None, tags),
        None => {
            let (value, tags) = split_tags(rest);
            (Some(value), tags)
        }
    };
    let mut row = Map::new();
    row.insert("line".into(), Value::from(line));
    if let Some(value) = value {
        row.insert("value".into(), Value::from(value));
    }
    for tag in tags {
        let (word, stated) = tag.split_once(' ')?;
        if word == "more" {
            let Value::Object(more) = serde_json::from_str(stated).ok()? else {
                return None;
            };
            row.extend(more);
            continue;
        }
        let (_, key) = FIELDS.iter().find(|(known, _)| *known == word)?;
        let parsed = stated
            .split('|')
            .map(|number| number.parse::<u64>().ok().map(Value::from))
            .collect::<Option<Vec<_>>>()?;
        let value = match (*key, parsed.as_slice()) {
            ("matchedLines", _) => Value::Array(parsed),
            (_, [single]) => single.clone(),
            ("endLine" | "column" | "count", _) => return None,
            _ => Value::Array(parsed),
        };
        row.insert((*key).into(), value);
    }
    Some(Value::Object(row))
}

/// Each hit of `rows` as an object: a [`hit_text`] string read back, an
/// object as it is. `None` when a string is not a hit string.
#[must_use]
pub fn hit_rows(rows: &[Value]) -> Option<Vec<Value>> {
    rows.iter()
        .map(|row| match row {
            Value::String(text) => hit_row(text),
            other => Some(other.clone()),
        })
        .collect()
}

/// A string's value and its tags: the last ` (` whose group, up to the `)`
/// that ends the string, reads as tags opens them; otherwise the rest is all
/// value (a value may hold ` (` itself).
fn split_tags(rest: &str) -> (&str, Vec<&str>) {
    let Some(inner) = rest.strip_suffix(')') else {
        return (rest, Vec::new());
    };
    for (at, _) in inner.rmatch_indices(" (") {
        // ` (` is ASCII, so both edges are character boundaries.
        if let (Some(value), Some(tags)) = (rest.get(..at), inner.get(at + 2..).and_then(tags_of)) {
            return (value, tags);
        }
    }
    (rest, Vec::new())
}

/// Whether `text` starts with a tag word and the space before its value.
fn opens_tag(text: &str) -> bool {
    TAGS.iter().any(|word| {
        text.strip_prefix(word)
            .is_some_and(|after| after.starts_with(' '))
    })
}

/// A group's tags, split before each `, ` that opens a tag word, `more`
/// taking the rest; `None` when the group opens no tag or a tag is not one.
fn tags_of(group: &str) -> Option<Vec<&str>> {
    if !opens_tag(group) {
        return None;
    }
    let mut tags = Vec::new();
    let mut tag = group;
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
    // Every tag but `more` is a word and numbers: anything else is value.
    tags.iter()
        .all(|tag| {
            tag.starts_with("more {")
                || tag.split_once(' ').is_some_and(|(_, numbers)| {
                    !numbers.is_empty()
                        && numbers.split('|').all(|number| {
                            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                        })
                })
        })
        .then_some(tags)
}

/// Response chars (UTF-16 units inside the published JSON string) the tag
/// group of a hit string adds for `tags` (each `<word> <numbers>`), the
/// separator after the value included: none without a tag.
#[must_use]
pub fn tag_group_units(tags: &[usize]) -> usize {
    if tags.is_empty() {
        0
    } else {
        // ` (` + `)`, then `, ` between tags.
        3 + tags.iter().sum::<usize>() + 2 * (tags.len() - 1)
    }
}

#[cfg(test)]
mod tests;
