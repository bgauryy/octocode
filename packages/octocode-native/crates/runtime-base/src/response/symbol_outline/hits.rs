//! A search hit as one line-first string, in the grammar of the declaration
//! rows ([`super::outline_lines`]): `"<line>:<value>[ (<tags>)]"`, its
//! gutter written and read by the one numbered-row writer and reader
//! ([`crate::response::numbered::push_numbered`],
//! [`crate::response::numbered::numbered_row`]), so a hit reads like the
//! matched source line it is. The tags, in this order and as they apply,
//! joined by `, `:
//! - `in N` (`in N|M`, one per `matchedLines` entry): `enclosing`;
//! - `declares N` (`declares N|M`): `declaration`;
//! - `to N`, `col N`, `endcol N`, `count N`: `endLine` (the hit's own last
//!   line, never a declaration's end), `column`, `endColumn` (exclusive),
//!   `count`;
//! - `lines A|B`: `matchedLines`;
//! - `role R`: `role` (lspSearch: declaration, call, import, self, reference);
//! - `at L:C|L:C`: `sites`, each other site of the hit's line (a line
//!   alone when it states no column);
//! - `through NAME at [PATH:]N`: `through`, the declaration a call
//!   dispatches through;
//! - `source S`: `source`, how a row outside the server's answer was found;
//! - `more {…}`: every other field, compact JSON, always last.
//!
//! A call or symbol row (`symbolName`, no `value`: an lspSearch caller,
//! callee or workspace symbol) is a declaration string
//! ([`super::outline_lines`]) whose gutter always states its span, one line
//! included (`"7-7:method f (at 9:1)"`): in a hit list a one-line string
//! with a span gutter is that row, never a hit (a hit's own row is `N:`).
//! A diagnostic (a row stating its own `message`) is no hit: its evidence is
//! that text, so it stays an object.
//!
//! A hit without `value` (a span equal to the request's one term) puts its
//! tags right after the gutter: `"<line>:(<tags>)"`. A hit whose value is a
//! numbered window (`contextLines`, a merged block, a match over several
//! lines) is the window alone, `"<n>-<text>\n<line>:<text> (<tags>)\n…"`:
//! its `:` rows are its hit lines, its tags trail the hit's own `:` row, and
//! a merged window's `matchedLines` (its `:` rows) is stated by those rows,
//! never by a `lines` tag. [`hit_text`] writes a
//! row only when [`hit_row`] reads it back whole; any other row stays an
//! object, so every field round-trips and a reader of rows takes both
//! ([`hit_rows`]).
use crate::response::numbered::{Mark, NumberedRow, numbered_row, push_numbered};
use serde_json::{Map, Value};

/// The tag words, in the order a string states them.
const TAGS: [&str; 12] = [
    "in", "declares", "to", "col", "endcol", "count", "lines", "role", "at", "through", "source",
    "more",
];

/// The tag words that state a value of their own grammar
/// ([`super::tags`]), each with the row field it states.
const VALUE_FIELDS: [(&str, &str); 4] = [
    ("role", "role"),
    ("at", "sites"),
    ("through", "through"),
    ("source", "source"),
];

/// Each tag word and the row field it states, `more` aside.
const FIELDS: [(&str, &str); 7] = [
    ("in", "enclosing"),
    ("declares", "declaration"),
    ("to", "endLine"),
    ("col", "column"),
    ("endcol", "endColumn"),
    ("count", "count"),
    ("lines", "matchedLines"),
];

/// `row` (a hit object with a `line`) as its string, or `None` when the
/// string would not read back as `row`: it then stays an object.
#[must_use]
pub fn hit_text(row: &Value) -> Option<String> {
    let fields = row.as_object()?;
    if fields.contains_key("message") {
        return None;
    }
    if !fields.contains_key("value") && fields.get("symbolName").is_some_and(Value::is_string) {
        return declaration_text(row);
    }
    let line = fields.get("line")?.as_u64()?;
    let value = match fields.get("value") {
        Some(value) => Some(value.as_str()?),
        None => None,
    };
    let window = value.and_then(window_rows);
    // A window's `:` rows state its matched lines: no `lines` tag repeats them.
    let stated_by_rows = window.as_ref().is_some_and(|rows| {
        !fields.contains_key("endLine")
            && fields.get("matchedLines") == Some(&Value::from(selected_lines(rows)))
    });
    let mut tags = Vec::new();
    for (word, key) in FIELDS {
        if key == "matchedLines" && stated_by_rows {
            continue;
        }
        if let Some(stated) = fields.get(key) {
            tags.push(format!("{word} {}", numbers(stated)?));
        }
    }
    let mut stated_values = Vec::new();
    for (word, key) in VALUE_FIELDS {
        let Some(stated) = fields.get(key) else {
            continue;
        };
        let text = match word {
            "at" => super::tags::positions_text(stated),
            "through" => super::tags::place_text(stated),
            _ => stated
                .as_str()
                .filter(|text| super::tags::plain_word(text))
                .map(str::to_owned),
        };
        if let Some(text) = text {
            tags.push(format!("{word} {text}"));
            stated_values.push(key);
        }
    }
    let more = fields
        .iter()
        .filter(|(key, _)| {
            !matches!(key.as_str(), "line" | "value")
                && !FIELDS.iter().any(|(_, field)| field == key)
                && !stated_values.contains(&key.as_str())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>();
    if !more.is_empty() {
        tags.push(format!("more {}", Value::Object(more)));
    }
    if let Some(rows) = window {
        let group = (!tags.is_empty()).then(|| format!(" ({})", tags.join(", ")));
        let hit = rows
            .iter()
            .position(|row| row.line == line && row.mark == Mark::Selected)?;
        let mut text = String::new();
        for (at, row) in value.unwrap_or_default().split('\n').enumerate() {
            if at > 0 {
                text.push('\n');
            }
            text.push_str(row);
            if at == hit
                && let Some(group) = &group
            {
                text.push_str(group);
            }
        }
        return (hit_row(&text).as_ref() == Some(row)).then_some(text);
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

/// The rows of a numbered window: two or more rows, each a numbered row,
/// at least one of them a `:` row. `None` for any other text.
fn window_rows(text: &str) -> Option<Vec<NumberedRow<'_>>> {
    if !text.contains('\n') {
        return None;
    }
    let rows = text
        .split('\n')
        .map(numbered_row)
        .collect::<Option<Vec<_>>>()?;
    rows.iter()
        .any(|row| row.mark == Mark::Selected)
        .then_some(rows)
}

/// The lines of a window's `:` rows, in order.
fn selected_lines(rows: &[NumberedRow<'_>]) -> Vec<u64> {
    rows.iter()
        .filter(|row| row.mark == Mark::Selected)
        .map(|row| row.line)
        .collect()
}

/// A window hit string read back ([`hit_text`]): the line of the one `:` row
/// whose tag group trails it (else the first `:` row), the window without
/// that group as its value, and its `:` rows as `matchedLines` when there
/// are several and neither `lines` nor `to` states them otherwise.
fn window_hit(text: &str) -> Option<Value> {
    let rows = window_rows(text)?;
    let mut tagged = None;
    for (at, row) in rows.iter().enumerate() {
        if row.mark != Mark::Selected {
            continue;
        }
        let (own, tags) = split_tags(row.text);
        if tags.is_empty() {
            continue;
        }
        if tagged.is_some() {
            return None;
        }
        tagged = Some((at, own.len(), tags));
    }
    let selected = selected_lines(&rows);
    let line = match &tagged {
        Some((at, _, _)) => rows[*at].line,
        None => *selected.first()?,
    };
    let mut value = String::with_capacity(text.len());
    for (at, (raw, row)) in text.split('\n').zip(&rows).enumerate() {
        if at > 0 {
            value.push('\n');
        }
        match &tagged {
            Some((tagged_at, own, _)) if *tagged_at == at => {
                let gutter = raw.len() - row.text.len();
                value.push_str(raw.get(..gutter + own)?);
            }
            _ => value.push_str(raw),
        }
    }
    let tags = tagged.map(|(_, _, tags)| tags).unwrap_or_default();
    let mut row = stated_row(line, Some(&value), &tags)?;
    if let Some(fields) = row.as_object_mut()
        && selected.len() > 1
        && !fields.contains_key("matchedLines")
        && !fields.contains_key("endLine")
    {
        fields.insert("matchedLines".into(), Value::from(selected));
    }
    Some(row)
}

/// The hit row a [`hit_text`] string states; `None` for a string that is
/// not one.
#[must_use]
pub fn hit_row(text: &str) -> Option<Value> {
    if let Some(row) = declaration_row(text) {
        return Some(row);
    }
    if let Some(row) = window_hit(text) {
        return Some(row);
    }
    let row = numbered_row(text).filter(|row| row.mark == Mark::Selected)?;
    let (line, rest) = (row.line, row.text);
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
    stated_row(line, value, &tags)
}

/// A hit row from its line, value and tags.
fn stated_row(line: u64, value: Option<&str>, tags: &[&str]) -> Option<Value> {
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
        if let Some((_, key)) = VALUE_FIELDS.iter().find(|(known, _)| *known == word) {
            let value = match word {
                "at" => super::tags::positions_of(stated)?,
                "through" => super::tags::place_of(stated)?,
                _ => Value::from(stated),
            };
            row.insert((*key).into(), value);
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
            ("endLine" | "column" | "endColumn" | "count", _) => return None,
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
    // Every tag is a word and a value of that word's grammar: anything else
    // is value.
    tags.iter()
        .all(|tag| {
            tag.split_once(' ')
                .is_some_and(|(word, value)| super::tags::value_reads(word, value))
        })
        .then_some(tags)
}

/// A call or symbol row (`symbolName` with its `line` and `endLine`, no
/// `value`) as its declaration string, the span stated even on one line;
/// `None` when the string would not read back as `row`.
fn declaration_text(row: &Value) -> Option<String> {
    let fields = row.as_object()?;
    let line = fields.get("line")?.as_u64()?;
    let end = fields.get("endLine")?.as_u64()?;
    (end >= line && !fields.contains_key("members")).then_some(())?;
    let written = super::outline_lines(std::slice::from_ref(row)).pop()?;
    let text = if end == line {
        // The outline writer leaves an end on the line out: state it.
        let rest = written.strip_prefix(&format!("{line}:"))?;
        format!("{line}-{line}:{rest}")
    } else {
        written
    };
    (declaration_row(&text).as_ref() == Some(row)).then_some(text)
}

/// The row a [`declaration_text`] string states: one line whose gutter is a
/// span `<line>-<end>:` (`end` at or after `line`); `None` for any other
/// text.
fn declaration_row(text: &str) -> Option<Value> {
    if text.contains('\n') {
        return None;
    }
    fn digits(text: &str) -> Option<(u64, &str)> {
        let end = text.bytes().take_while(u8::is_ascii_digit).count();
        let (number, rest) = text.split_at(end);
        (!number.is_empty() && !number.starts_with('0'))
            .then(|| number.parse::<u64>().ok().map(|number| (number, rest)))
            .flatten()
    }
    let (line, rest) = digits(text)?;
    let (end, rest) = digits(rest.strip_prefix('-')?)?;
    let body = rest.strip_prefix(':')?;
    (end >= line).then_some(())?;
    let outline = if end == line {
        format!("{line}:{body}")
    } else {
        text.to_owned()
    };
    let (depth, mut row) = super::outline_row(&outline)?;
    (depth == 0).then_some(())?;
    if end == line {
        row.as_object_mut()?
            .insert("endLine".into(), Value::from(end));
    }
    Some(row)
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
