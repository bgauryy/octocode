//! Text for every row without a line format. A row's `data` prints as
//! indented `key: value` text: a multi-line string as a `key: |` block of its
//! lines, an object or a list of objects nested under its key (`- ` leads
//! each list item), a list of strings one `- ` item per line, numbers and
//! flags inline. A list whose items all hold the same single field names it
//! once (`<list>[].<field>:`); a list of flat rows prints as a [`table`].
//! (An `structureSearch` syntax tree's `nodes` are plain strings, one `- ` item
//! each; asked with provenance they are `{node, sourceRange}` objects.) A
//! field every object of a list holds with one single-word value is stated
//! once after the list's key in `[ … ]` ([`once::item_constants`]). A
//! top-level block of numbered source lines (`N:text`, `N-text`, a read's
//! `content`, with `--` between its windows) prints them unindented: their
//! numbers set them apart. A piece of a text split over pages (`rowPart.text`
//! points at it, or the page states `continuesLine`: it opens inside a
//! source line) prints every line it holds indented under its key, whatever
//! the piece holds, so the pieces join back exactly ([`piece`]). Every field
//! prints; nothing is clipped.
use super::follow::split_stated;
use super::once;
use super::printable::one_line;
use super::table::{fact_table, is_word, table};
use super::text::words;
use super::{Row, tail};
use serde_json::{Map, Value};

/// A row as `key: value` text. The fields of `data` the trailer states
/// (done facts, warnings, hints) print there, as they do for a line format.
pub(super) fn generic(row: &Map<String, Value>, query: &Value) -> Row {
    let data = row
        .get("data")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let (stated, mut shown) = split_stated(data);
    // What a walk skipped reads as the one line every row prints.
    once::skipped_line(&mut shown);
    let mut body = Vec::new();
    let split = split_field(row);
    for (key, value) in &shown {
        match value {
            Value::String(text) if split == Some(key.as_str()) => piece(key, text, &mut body),
            _ => entry(&format!("{key}:"), value, "", &mut body),
        }
    }
    tail(query, row, stated, Vec::new(), body)
}

/// The field of `data` this row holds a piece of: `rowPart.text` points at
/// the text a page split (`/data/content`), and a page that opens inside a
/// source line (`continuesLine`) continues its `content`.
fn split_field(row: &Map<String, Value>) -> Option<&str> {
    let pointed = row
        .get("rowPart")
        .and_then(|part| part.get("text"))
        .and_then(Value::as_str)
        .and_then(|pointer| pointer.strip_prefix("/data/"))
        .filter(|key| !key.contains('/'));
    let continued = row
        .get("data")
        .is_some_and(|data| data.get(CONTINUES_LINE).is_some())
        .then_some(CONTINUED_FIELD);
    pointed.or(continued)
}

/// What a page that opens inside a source line states, and the field whose
/// text it continues.
const CONTINUES_LINE: &str = "continuesLine";
const CONTINUED_FIELD: &str = "content";

/// One piece of a split text: `key: |`, then every line of the piece
/// indented, a final line break as a last empty line. Each piece prints in
/// this one layout, so stripping the indent, joining a piece's lines with
/// line breaks and appending the pieces in order rebuilds the text.
fn piece(key: &str, text: &str, out: &mut Vec<String>) {
    out.push(format!("{key}: |"));
    out.extend(text.split('\n').map(|line| format!("  {line}")));
}

/// A field that fits unambiguously on one line without nested blocks, used to
/// pack consecutive fields at deep indentation (`indent.len() >= 6`).
fn inline_deep_field(key: &str, value: &Value) -> Option<String> {
    match value {
        v if is_word(v) => {
            let text = match v {
                Value::String(text) => one_line(text).into_owned(),
                other => other.to_string(),
            };
            Some(format!("{key}: {text}"))
        }
        Value::Object(fields) if fields.is_empty() => Some(format!("{key}: {{}}")),
        Value::Object(fields) if fields.values().all(is_word) => {
            Some(format!("{key}: ({})", words(fields)))
        }
        Value::Array(items)
            if !items.is_empty()
                && items.iter().all(|item| {
                    is_word(item) && !item.as_str().is_some_and(|s| s.contains(','))
                }) =>
        {
            let items: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(text) => one_line(text).into_owned(),
                    other => other.to_string(),
                })
                .collect();
            Some(format!("{key}: {}", items.join(",")))
        }
        Value::Array(items) => {
            if let Some((field, values)) = only_field(items)
                && let [only] = values.as_slice()
                && is_word(only)
            {
                let text = match only {
                    Value::String(text) => one_line(text).into_owned(),
                    other => other.to_string(),
                };
                return Some(format!("{key}[].{field}: {text}"));
            }
            let pairs = single_field_pairs(items)?;
            Some(format!("{key}: ({})", pairs.join(", ")))
        }
        _ => None,
    }
}

/// Each field of `fields` at `indent`; at nested depth (`indent.len() >= 4`),
/// consecutive single-word scalar fields share one line (and at `>= 6`, flat
/// inline metadata fields too) so deep records do not spend more bytes on
/// indentation than JSON spends on punctuation.
pub(super) fn object(fields: &Map<String, Value>, indent: &str, out: &mut Vec<String>) {
    if indent.len() < 4 {
        for (key, value) in fields {
            entry(&format!("{indent}{key}:"), value, indent, out);
        }
        return;
    }
    let deep = indent.len() >= 6;
    let mut run: Vec<String> = Vec::new();
    let flush = |run: &mut Vec<String>, out: &mut Vec<String>| {
        if !run.is_empty() {
            out.push(format!("{indent}{}", run.join("  ")));
            run.clear();
        }
    };
    for (key, value) in fields {
        let inline = if deep {
            inline_deep_field(key, value)
        } else if is_word(value) {
            let text = match value {
                Value::String(text) => one_line(text).into_owned(),
                other => other.to_string(),
            };
            Some(format!("{key}: {text}"))
        } else {
            None
        };
        if let Some(piece) = inline {
            run.push(piece);
        } else {
            flush(&mut run, out);
            entry(&format!("{indent}{key}:"), value, indent, out);
        }
    }
    flush(&mut run, out);
}

/// `head` (`key:` or `-`) and `value`, nested `indent` deep.
fn entry(head: &str, value: &Value, indent: &str, out: &mut Vec<String>) {
    let inner = format!("{indent}  ");
    // Items that all hold the same single field name it once, in the head:
    // `<list>[].<field>:`, then each item's value. (`structureSearch` `nodes` are
    // plain strings, or `{node, sourceRange}` with provenance: neither is
    // such a list.)
    if let Value::Array(items) = value
        && let Some(key) = head.strip_suffix(':')
        && let Some((field, values)) = only_field(items)
    {
        return entry(
            &format!("{key}[].{field}:"),
            &Value::Array(values),
            indent,
            out,
        );
    }
    if let Value::Array(items) = value
        && head.ends_with(':')
        && let Some(pairs) = single_field_pairs(items)
    {
        return out.push(format!("{head} {}", pairs.join(", ")));
    }
    if let Value::Array(items) = value
        && let Some(key) = head.strip_suffix(':')
        && let Some(mut lines) = fact_table(key.trim_start(), items, indent)
            .or_else(|| table(key.trim_start(), items, indent))
    {
        return out.append(&mut lines);
    }
    if !indent.is_empty()
        && let Value::Array(items) = value
        && let [only] = items.as_slice()
        && let Some(key) = head.strip_suffix(':')
        && needs_block(only)
        && let Some(fields) = only.as_object()
    {
        out.push(format!("{key}[]:"));
        return object(fields, &inner, out);
    }
    match value {
        Value::String(text) if text.contains('\n') => {
            out.push(format!("{head} |"));
            match numbered_lines(text).filter(|_| indent.is_empty()) {
                Some(lines) => out.extend(lines.into_iter().map(str::to_owned)),
                None => out.extend(body_lines(text).map(|line| format!("{inner}{line}"))),
            }
        }
        Value::String(text) if text.is_empty() => out.push(format!("{head} \"\"")),
        Value::String(text) => out.push(format!("{head} {text}")),
        Value::Object(fields) if fields.is_empty() => out.push(format!("{head} {{}}")),
        // A flat object of single words reads as words: `unit lines offset 0 hasMore`.
        Value::Object(fields)
            if fields.values().all(is_word) || (!indent.is_empty() && is_flat_words(fields)) =>
        {
            out.push(format!("{head} {}", words(fields)));
        }
        Value::Object(fields) => {
            out.push(head.to_owned());
            object(fields, &inner, out);
        }
        Value::Array(items) if items.is_empty() => out.push(format!("{head} []")),
        Value::Array(items)
            if items
                .iter()
                .all(|item| is_word(item) && !item.as_str().is_some_and(|s| s.contains(','))) =>
        {
            let items: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(text) => one_line(text).into_owned(),
                    other => other.to_string(),
                })
                .collect();
            out.push(format!("{head} {}", items.join(", ")));
        }
        Value::Array(items) => {
            let constants = once::item_constants(items, true);
            if constants.is_empty() {
                out.push(head.to_owned());
            } else {
                out.push(format!("{head}  [{}]", words(&constants)));
            }
            let mixed_strings = items.iter().any(Value::is_string);
            let items: Vec<Value> = items
                .iter()
                .map(|item| {
                    let stripped = once::without_constants(item, &constants);
                    if mixed_strings {
                        commit_item(&stripped).unwrap_or(stripped)
                    } else {
                        stripped
                    }
                })
                .collect();
            // One layout per array: a row of single words stays inline only
            // when every row of its array does.
            let block = items.iter().any(needs_block);
            for item in &items {
                list_item(item, &inner, block, out);
            }
        }
        other => out.push(format!("{head} {other}")),
    }
}

/// The lines of a multi-line value as the layout prints them: a final line
/// break ends the last line, so it starts no line of its own.
fn body_lines(text: &str) -> std::str::Split<'_, char> {
    text.strip_suffix('\n').unwrap_or(text).split('\n')
}

/// What separates the windows of numbered source lines: the line rg prints
/// between groups.
const WINDOW_SEPARATOR: &str = "--";

/// The lines of a value that is numbered source lines (`N:text`, `N-text`,
/// the value's final line break ending its last line), one window or
/// several with [`WINDOW_SEPARATOR`] between them; `None` for any other.
fn numbered_lines(text: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = body_lines(text).collect();
    let numbered =
        |line: &str| octocode_runtime_base::response::numbered::numbered_row(line).is_some();
    // A separator stands between two source lines, never first or last.
    let between = |at: usize| {
        at > 0
            && lines.get(at - 1).is_some_and(|line| numbered(line))
            && lines.get(at + 1).is_some_and(|line| numbered(line))
    };
    lines
        .iter()
        .enumerate()
        .all(|(at, line)| numbered(line) || (*line == WINDOW_SEPARATOR && between(at)))
        .then_some(lines)
}

/// The field and the values of a list whose items are all objects holding
/// that one field; `None` for any other list.
fn only_field(items: &[Value]) -> Option<(String, Vec<Value>)> {
    let field = items.first()?.as_object()?.keys().next()?.clone();
    let values = items
        .iter()
        .map(|item| {
            let fields = item.as_object().filter(|fields| fields.len() == 1)?;
            // A nested single-field list would name two fields in one head.
            fields
                .get(&field)
                .filter(|value| !value.is_array())
                .cloned()
        })
        .collect::<Option<Vec<_>>>()?;
    Some((field, values))
}

/// Heterogeneous single-field word objects (`[{"introduced": "0"}, {"fixed": "1.2"}]`)
/// as inline `key value, key value` pairs without table filler cells.
fn single_field_pairs(items: &[Value]) -> Option<Vec<String>> {
    if items.len() < 2 {
        return None;
    }
    items
        .iter()
        .map(|item| {
            let fields = item.as_object().filter(|fields| fields.len() == 1)?;
            let (key, value) = fields.iter().next()?;
            if !is_word(value) || value.as_str().is_some_and(|s| s.contains(',')) {
                return None;
            }
            let text = match value {
                Value::String(text) => one_line(text).into_owned(),
                other => other.to_string(),
            };
            Some(format!("{key} {text}"))
        })
        .collect()
}

fn is_flat_words(fields: &Map<String, Value>) -> bool {
    fields.values().all(|value| match value {
        Value::Array(items) => {
            !items.is_empty()
                && items
                    .iter()
                    .all(|item| is_word(item) && !item.as_str().is_some_and(|s| s.contains(',')))
        }
        other => is_word(other),
    })
}

/// A commit object beside commit strings (`commit::line`), formatted as that
/// same one-line commit with its extra scalar fields (`merge`, `committer`, …)
/// in `[ … ]` so a mixed commit list keeps one layout per commit.
fn commit_item(item: &Value) -> Option<Value> {
    let fields = item.as_object()?;
    let sha = fields.get("commitSha")?.as_str()?;
    let date = fields.get("committedAt")?.as_str()?;
    let author = fields.get("author")?.as_str()?;
    let headline = fields.get("messageHeadline")?.as_str()?;
    if sha.is_empty()
        || sha.contains(char::is_whitespace)
        || date.is_empty()
        || date.contains(char::is_whitespace)
        || author.is_empty()
        || author.contains('\n')
        || author.contains(": ")
        || headline.contains('\n')
    {
        return None;
    }
    let mut extra = fields.clone();
    for key in ["commitSha", "committedAt", "author", "messageHeadline"] {
        extra.shift_remove(key);
    }
    if extra.values().any(|v| {
        v.is_object()
            || v.as_array()
                .is_some_and(|arr| arr.iter().any(|elem| elem.is_object() || elem.is_array()))
    }) {
        return None;
    }
    let base = format!("{sha} {date} {author}: {headline}");
    Some(Value::String(if extra.is_empty() {
        base
    } else {
        format!("{base}  [{}]", words(&extra))
    }))
}

/// An object row that cannot read as one line of words.
fn needs_block(item: &Value) -> bool {
    matches!(item, Value::Object(fields) if !fields.is_empty() && !fields.values().all(is_word))
}

/// One list item: `- value`, or an object's first field on the `- ` line
/// and the rest aligned under it (`block`: for every object row, however
/// few words it has).
fn list_item(item: &Value, indent: &str, block: bool, out: &mut Vec<String>) {
    match item {
        Value::Object(fields) if !fields.is_empty() && (block || needs_block(item)) => {
            let start = out.len();
            let nested = format!("{indent}  ");
            object(fields, &nested, out);
            if let Some(first) = out.get_mut(start) {
                let tail = first.strip_prefix(&nested).unwrap_or(first.as_str());
                *first = format!("{indent}- {tail}");
            }
        }
        _ => entry(&format!("{indent}-"), item, indent, out),
    }
}

#[cfg(test)]
mod tests;
