//! Search hit lists as line-first hit strings
//! ([`crate::response::symbol_outline::hit_text`]), formed here from the
//! sealed objects and never by a tool, as declaration lists are
//! ([`super::outline`]): the output gate judges a hit's fields as leaves, and
//! joining the redacted leaves after it keeps every redaction.
use super::pattern::Pattern;
use serde_json::Value;

/// Turns each object hit of the lists `lists` names into its string; a hit
/// whose string would not read back as it (and a string) stays. A hit on
/// the line of the declaration it declares leaves `declaration` out: the
/// declaration row beside it states that line ([`declared_lines`]). It stays,
/// with the declaration's name, where the line alone does not say which
/// declaration the hit declares: another listed one opens on it, another row
/// shows it, or the tool says so (a one-item array: the line opens one the
/// entry does not list, or the row shows a part of it). With the
/// declaration list beside it in `hit_named` (the contract says so), that
/// row then states no name the hit's own line tells ([`unnamed`]), unless
/// another hit names the declaration by index: `in N` leads to a name in one
/// step.
pub(crate) fn apply(lists: &[Pattern], hit_named: &[Pattern], data: &mut Value) {
    for list in lists {
        let holder = list.parent();
        let hit_named = hit_named.iter().any(|named| named.parent() == holder);
        for found in list.matches(data).into_iter().rev() {
            let pointer = found.pointer();
            let file = pointer.rsplit_once('/').map(|(file, _)| file.to_owned());
            let lines = file
                .as_ref()
                .and_then(|file| data.pointer(&format!("{file}/declarations")))
                .map(declared_lines)
                .unwrap_or_default();
            let opening = counts(lines.iter().copied().flatten());
            // Declarations a hit opens on its own line, with that line's text.
            let mut spelled = Vec::new();
            if let Some(Value::Array(items)) = data.pointer_mut(&pointer) {
                let showing = counts(items.iter().filter_map(|item| item["line"].as_u64()));
                for item in items.iter_mut() {
                    let Some(fields) = item.as_object_mut() else {
                        continue;
                    };
                    let one_of_several = match fields.get("declaration") {
                        Some(Value::Array(one)) if one.len() == 1 => one.first().cloned(),
                        _ => None,
                    };
                    let line = fields.get("line").and_then(Value::as_u64);
                    let alone = one_of_several.is_none()
                        && line.is_some_and(|line| {
                            opening.get(&line) == Some(&1) && showing.get(&line) == Some(&1)
                        });
                    if let Some(index) = one_of_several {
                        fields.insert("declaration".to_owned(), index);
                    }
                    let declared = fields
                        .get("declaration")
                        .and_then(Value::as_u64)
                        .and_then(|index| usize::try_from(index).ok())
                        .and_then(|index| lines.get(index).copied().flatten());
                    // `declaration` goes either way; the entry loses its
                    // name only when the line tells it ([`unnamed`]).
                    if alone
                        && declared == line
                        && let Some((index, text)) = fields
                            .shift_remove("declaration")
                            .and_then(|index| index.as_u64())
                            .zip(own_line(fields))
                    {
                        spelled.push((index, text));
                    }
                }
                if hit_named {
                    let named = named_by_index(items);
                    spelled.retain(|(index, _)| !named.contains(index));
                } else {
                    spelled.clear();
                }
                for item in items.iter_mut().filter(|item| item.is_object()) {
                    if let Some(text) = crate::response::symbol_outline::hit_text(item) {
                        *item = Value::String(text);
                    }
                }
            }
            for (index, text) in spelled {
                let at = file
                    .as_ref()
                    .map(|file| format!("{file}/declarations/{index}"));
                if let Some(entry) = at.and_then(|at| data.pointer_mut(&at))
                    && let Some(short) = entry.as_str().and_then(|row| unnamed(row, &text))
                {
                    *entry = Value::String(short);
                }
            }
        }
    }
}

/// How many of `lines` name each line.
fn counts(lines: impl Iterator<Item = u64>) -> std::collections::HashMap<u64, usize> {
    let mut counts = std::collections::HashMap::new();
    for line in lines {
        *counts.entry(line).or_default() += 1;
    }
    counts
}

/// The declarations `items` still name by index (`enclosing`,
/// `declaration`: one index, or one per hit line of a merged window).
fn named_by_index(items: &[Value]) -> std::collections::HashSet<u64> {
    items
        .iter()
        .flat_map(|item| ["enclosing", "declaration"].map(|key| &item[key]))
        .flat_map(|named| match named {
            Value::Array(indexes) => indexes.as_slice(),
            one => std::slice::from_ref(one),
        })
        .filter_map(Value::as_u64)
        .collect()
}

/// The text of a hit's own line: its `:` row when its value is a numbered
/// window, else its value up to its first line break (a match over several
/// lines starts on it). `None` for a hit that shows no text, and for a
/// window several hits share: which declaration holds each of them is not
/// always told by index, so the entry says its name.
fn own_line(fields: &serde_json::Map<String, Value>) -> Option<String> {
    use crate::response::numbered::{Mark, numbered_row};
    let value = fields.get("value")?.as_str()?;
    let line = fields.get("line")?.as_u64()?;
    let rows = value
        .split('\n')
        .map(numbered_row)
        .collect::<Option<Vec<_>>>()
        .filter(|rows| value.contains('\n') && rows.iter().any(|row| row.mark == Mark::Selected));
    let hit_rows = |rows: &[crate::response::numbered::NumberedRow<'_>]| {
        rows.iter().filter(|row| row.mark == Mark::Selected).count()
    };
    match rows {
        Some(rows) if hit_rows(&rows) > 1 && !fields.contains_key("endLine") => None,
        Some(rows) => rows
            .iter()
            .find(|row| row.line == line && row.mark == Mark::Selected)
            .map(|row| row.text.to_owned()),
        None => value.split('\n').next().map(str::to_owned),
    }
}

/// Declaration string `row` (`<line>-<end>:<kind> <name>`, no tags) without
/// its name when `text`, the line that opens it, says which of its words that
/// is ([`octocode_engine::search::tells_name`]): `<line>-<end>:<kind>`, a
/// nameless entry whose name is its hit's. `None` when the line does not, or
/// the row states more than a span, a kind and a name.
fn unnamed(row: &str, text: &str) -> Option<String> {
    let (indent, fields) = crate::response::symbol_outline::outline_row(row)?;
    let fields = fields.as_object()?;
    let name = fields.get("symbolName")?.as_str()?;
    let kind = fields.get("kind")?.as_str()?;
    let line = fields.get("line")?.as_u64()?;
    if indent != 0
        || !octocode_engine::search::tells_name(text, name)
        || fields
            .keys()
            .any(|key| !matches!(key.as_str(), "symbolName" | "kind" | "line" | "endLine"))
    {
        return None;
    }
    let end = fields
        .get("endLine")
        .and_then(Value::as_u64)
        .unwrap_or(line);
    let mut short = String::new();
    crate::response::numbered::push_span(&mut short, line, end, kind);
    // The short row must read back as the same span and kind, nameless.
    let (_, back) = crate::response::symbol_outline::outline_row(&short)?;
    (back.get("kind") == fields.get("kind")
        && back.get("line") == fields.get("line")
        && back.get("endLine") == fields.get("endLine")
        && back.get("symbolName").and_then(Value::as_str) == Some(""))
    .then_some(short)
}

/// The line each declaration of a file's `declarations` opens on, by index:
/// an outline string's first line, an object's `line`.
fn declared_lines(declarations: &Value) -> Vec<Option<u64>> {
    declarations
        .as_array()
        .into_iter()
        .flatten()
        .map(|declaration| match declaration {
            Value::String(text) => {
                crate::response::numbered::span_row(text).map(|(line, _, _)| line)
            }
            other => other.get("line").and_then(Value::as_u64),
        })
        .collect()
}
