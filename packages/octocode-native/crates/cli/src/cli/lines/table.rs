//! A list of flat rows as a table: `key[]: col col text` names the columns
//! once, then each row is one indented line of its values in that order.
//! A row qualifies when every field is a scalar on one line or a flat list
//! (`labels`, `topics`) that one cell holds: its items joined by `,` when
//! each is a word, by `, ` (free text) otherwise. At most one field of the
//! list holds free text (a value with a space, or empty); that
//! field is the last column, so it reads to the end of the line. Columns
//! keep the rows' field order otherwise, which puts identity first. A field
//! with the same single-word value on every row is stated once after the
//! head in `[ … ]`, as a path's other fields are. A row without a field
//! prints `-` in its column; the columns after its last field are left out
//! (a row ends early). Any other list keeps its `key: value` layout.
//! Counts by file are such a table, the count first ([`count_table`]).
//! A flat list in a note is one such cell ([`list_cell`]). A list of fact
//! lines (`<id> k=v…: text`, a search hit the response states as one line)
//! is such a table too, its `id`, each `k`, then its `text` ([`fact_rows`]).
use super::printable::one_line;
use super::text::words;
use serde_json::{Map, Value};

/// The mark of a field a row does not have.
const ABSENT: &str = "-";
/// How a cell spells an empty text.
const EMPTY: &str = "\"\"";
/// The text of a fact line, always its table's last column ([`fact_table`]).
const TEXT: &str = "text";

/// A value no wider than one word: it reads unambiguously among words.
pub(super) fn is_word(value: &Value) -> bool {
    match value {
        Value::String(text) => !text.is_empty() && !text.contains(char::is_whitespace),
        Value::Number(_) | Value::Bool(_) | Value::Null => true,
        _ => false,
    }
}

/// A flat list as one cell, so its row stays one line: its words joined by
/// `,` (a word itself), or by `, ` when an item holds a space (free text).
/// `None` for a list no cell holds unambiguously: an item that is a list, an
/// object, empty, on several lines or holding a comma.
pub(super) fn list_cell(items: &[Value]) -> Option<Value> {
    let texts = items
        .iter()
        .map(|item| match item {
            Value::String(text) if !text.is_empty() && !text.contains([',', '\n']) => {
                Some(text.clone())
            }
            Value::Number(_) | Value::Bool(_) => Some(item.to_string()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let separator = if items.iter().all(is_word) { "," } else { ", " };
    Some(Value::String(if texts.is_empty() {
        "[]".to_owned()
    } else {
        texts.join(separator)
    }))
}

/// `items` as table lines under `key` at `indent`; `None` when they are not
/// flat rows with at most one free-text field.
pub(super) fn table(key: &str, items: &[Value], indent: &str) -> Option<Vec<String>> {
    table_ending_in(None, key, items, indent)
}

/// A list of fact lines as a table ([`fact_rows`]): its text is the last
/// column on every row that has one, never stated once in the head, so a
/// reader takes what follows the other cells as the text.
pub(super) fn fact_table(key: &str, items: &[Value], indent: &str) -> Option<Vec<String>> {
    table_ending_in(Some(TEXT), key, &fact_rows(items)?, indent)
}

/// [`table`], its free-text column the field `last` where the caller knows
/// it; else the one field that holds free text.
fn table_ending_in(
    last: Option<&str>,
    key: &str,
    items: &[Value],
    indent: &str,
) -> Option<Vec<String>> {
    if items.is_empty() {
        return None;
    }
    let rows: Vec<Map<String, Value>> = items
        .iter()
        .map(|item| {
            let fields = item.as_object().filter(|fields| !fields.is_empty())?;
            fields
                .iter()
                .map(|(name, value)| match value {
                    Value::Array(items) => list_cell(items).map(|cell| (name.clone(), cell)),
                    value => Some((name.clone(), value.clone())),
                })
                .collect::<Option<Map<_, _>>>()
        })
        .collect::<Option<_>>()?;
    let mut columns: Vec<&str> = Vec::new();
    let mut free = last.filter(|name| rows.iter().any(|row| row.contains_key(*name)));
    for row in &rows {
        for (name, value) in row.iter() {
            match value {
                // A text a cell's mark spells would read as that mark.
                Value::String(text)
                    if text.contains('\n') || [ABSENT, EMPTY].contains(&text.as_str()) =>
                {
                    return None;
                }
                Value::Array(_) | Value::Object(_) => return None,
                _ => {}
            }
            if !columns.contains(&name.as_str()) {
                columns.push(name);
            }
            if !is_word(value) {
                match free {
                    Some(other) if other != name.as_str() => return None,
                    _ => free = Some(name.as_str()),
                }
            }
        }
    }
    if let Some(free) = free {
        columns.retain(|name| *name != free);
        columns.push(free);
    }
    // Only a list states a field once for all its rows; the first column
    // (identity) stays on each row.
    let mut stated = Map::new();
    if rows.len() > 1 {
        for name in columns.iter().skip(1).filter(|name| last != Some(**name)) {
            let first = rows[0].get(*name).filter(|value| is_word(value));
            if let Some(first) = first
                && rows.iter().all(|row| row.get(*name) == Some(first))
            {
                stated.insert((*name).to_owned(), first.clone());
            }
        }
        columns.retain(|name| !stated.contains_key(*name));
    }
    let mut head = format!("{indent}{key}[]: {}", columns.join(" "));
    if !stated.is_empty() {
        head.push_str(&format!("  [{}]", words(&stated)));
    }
    let mut lines = vec![head];
    for row in &rows {
        // A row ends at its last field: a trailing `-` marks nothing, since
        // no later cell follows to be misplaced. The first column stays.
        let held = columns
            .iter()
            .rposition(|name| row.contains_key(*name))
            .map_or(1, |last| last + 1);
        let cells: Vec<String> = columns
            .iter()
            .take(held)
            .map(|name| match row.get(*name) {
                None => ABSENT.to_owned(),
                Some(Value::String(text)) if text.is_empty() => EMPTY.to_owned(),
                Some(Value::String(text)) => one_line(text).into_owned(),
                Some(other) => other.to_string(),
            })
            .collect();
        lines.push(format!("{indent}  {}", cells.join(" ")));
    }
    Some(lines)
}

/// Counts by file (two or more files, each only its `path` and one
/// whole-number field, the same field on every file: whatever count the view
/// gives, `matchCount` or `matchedLineCount`) as a table, the count first as
/// `uniq -c` prints it: `files[]: matchCount path`, then `389 a.rs` per file.
/// `None` for any other files.
pub(super) fn count_table(files: &[Value]) -> Option<Vec<String>> {
    if files.len() < 2 {
        return None;
    }
    let mut shared: Option<&String> = None;
    let rows = files
        .iter()
        .map(|file| {
            let fields = file.as_object().filter(|fields| fields.len() == 2)?;
            let path = fields.get("path")?.as_str()?;
            let (field, count) = fields.iter().find(|(field, _)| *field != "path")?;
            let count = count.as_u64()?;
            if *shared.get_or_insert(field) != field {
                return None;
            }
            let mut row = Map::new();
            row.insert(field.clone(), count.into());
            row.insert("path".into(), path.into());
            Some(Value::Object(row))
        })
        .collect::<Option<Vec<_>>>()?;
    table("files", &rows, "")
}

/// Files grouped by folder (folder groups `{dir, files: [{name, …}]}` and
/// flat rows `{path, …}` beside them) whose entries all state the same
/// counts or lists (`matchCount`, `termCounts`, `matchedLines`) as one table:
/// `files[]: <field>… name` once, then each folder `dir/` with its files
/// indented under it, and a flat row by its path. A count stands before a
/// list, and the name last, so it reads to the end of its line. `None` for
/// any other files.
pub(super) fn grouped_table(files: &[Value]) -> Option<Vec<String>> {
    /// A file's fields but its `name` as words, a list as one word.
    fn cells<'a>(file: &'a Map<String, Value>, named: &str) -> Option<Vec<(&'a str, String)>> {
        let mut cells = file
            .iter()
            .filter(|(field, _)| *field != named)
            .map(|(field, value)| match value {
                Value::Array(items) => {
                    let cell = list_cell(items).filter(is_word)?;
                    Some((true, field.as_str(), cell.as_str()?.to_owned()))
                }
                Value::Number(count) => Some((false, field.as_str(), count.to_string())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        cells.sort_by_key(|(list, field, _)| (*list, *field));
        (!cells.is_empty()).then(|| {
            cells
                .into_iter()
                .map(|(_, field, cell)| (field, cell))
                .collect()
        })
    }
    let mut columns: Option<Vec<String>> = None;
    let mut row = |file: &'_ Map<String, Value>, named: &str| -> Option<String> {
        let name = file.get(named)?.as_str()?;
        let cells = cells(file, named)?;
        let stated = cells.iter().map(|(field, _)| field.to_string());
        let columns = columns.get_or_insert_with(|| stated.clone().collect());
        if !stated.eq(columns.iter().cloned()) {
            return None;
        }
        let words: Vec<String> = cells.into_iter().map(|(_, cell)| cell).collect();
        Some(format!("{} {}", words.join(" "), one_line(name)))
    };
    let mut body = Vec::new();
    let mut grouped = false;
    for file in files {
        let file = file.as_object()?;
        let Some(dir) = file.get("dir") else {
            body.push(row(file, "path")?);
            continue;
        };
        let entries = file.get("files")?.as_array().filter(|_| file.len() == 2)?;
        grouped = true;
        body.push(format!(
            "{}/",
            one_line(dir.as_str()?.trim_end_matches('/'))
        ));
        for entry in entries {
            body.push(format!("  {}", row(entry.as_object()?, "name")?));
        }
    }
    let columns = columns.filter(|_| grouped)?;
    let mut lines = vec![format!("files[]: {} name", columns.join(" "))];
    lines.append(&mut body);
    Some(lines)
}

/// The fields of one fact line `<id> k=v…[: text]` in the published grammar
/// (`express@5.1.0 downloadsMonthly=9: Fast web framework`): `id` a word,
/// each `k=v` a field named by a word and valued by a word, and the text
/// after the first `: `. `None` for a line it would not rebuild exactly, or
/// whose words end in `:` (the text would open earlier).
pub(super) fn fact_fields(line: &str) -> Option<Map<String, Value>> {
    let (head, text) = match line.split_once(": ") {
        Some((head, text)) => (head, Some(text)),
        None => (line, None),
    };
    let mut words = head.split(' ');
    let id = words
        .next()
        .filter(|id| !id.is_empty() && !id.contains(['=', '\t']))?;
    let mut fields = Map::new();
    fields.insert("id".into(), Value::from(id));
    for word in words {
        let (name, value) = word.split_once('=')?;
        let named = name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && name.chars().all(|letter| letter.is_ascii_alphanumeric());
        if !named
            || value.is_empty()
            || value.contains(char::is_whitespace)
            || matches!(name, "id" | "text")
            || fields.contains_key(name)
        {
            return None;
        }
        fields.insert(name.into(), Value::from(value));
    }
    if let Some(text) = text {
        fields.insert("text".into(), Value::from(text));
    }
    let words_end_open = fields
        .iter()
        .filter(|(name, _)| *name != "text")
        .any(|(_, value)| value.as_str().is_some_and(|word| word.ends_with(':')));
    (!words_end_open && fact_line(&fields).as_deref() == Some(line)).then_some(fields)
}

/// The fact line `fields` states, `<id> k=v…[: text]`: what a reader
/// rebuilds from a row of a fact table.
fn fact_line(fields: &Map<String, Value>) -> Option<String> {
    let mut line = fields.get("id")?.as_str()?.to_owned();
    for (name, value) in fields {
        if !matches!(name.as_str(), "id" | "text") {
            line.push_str(&format!(" {name}={}", value.as_str()?));
        }
    }
    if let Some(text) = fields.get("text") {
        line.push_str(&format!(": {}", text.as_str()?));
    }
    Some(line)
}

/// A list of two or more fact lines, at least one stating a field, as
/// the rows of a table: `id`, each field in one order every line keeps,
/// then `text`, which stands last on its line and in its row whichever
/// lines have one. `None` for any other list, so it keeps its layout.
fn fact_rows(items: &[Value]) -> Option<Vec<Value>> {
    if items.len() < 2 {
        return None;
    }
    let rows = items
        .iter()
        .map(|item| fact_fields(item.as_str()?))
        .collect::<Option<Vec<_>>>()?;
    if rows.iter().all(|row| {
        row.keys()
            .all(|name| matches!(name.as_str(), "id" | "text"))
    }) {
        return None;
    }
    // One field order for every line, so each row rebuilds its own line.
    let mut order: Vec<&str> = Vec::new();
    for row in &rows {
        for name in row.keys().filter(|name| *name != TEXT) {
            if !order.contains(&name.as_str()) {
                order.push(name);
            }
        }
    }
    let ordered = rows.iter().all(|row| {
        row.keys()
            .filter(|name| *name != TEXT)
            .map(|name| order.iter().position(|seen| seen == name))
            .collect::<Option<Vec<_>>>()
            .is_some_and(|at| at.windows(2).all(|pair| pair[0] < pair[1]))
    });
    ordered.then(|| rows.into_iter().map(Value::Object).collect())
}

/// The rows of every fact table `text` prints, each the fields of its line
/// ([`fact_fields`]): a field the head states once (`[k v]`) on each row, an
/// absent (`-`) cell left out. What a reader rebuilds each line from.
#[cfg(test)]
pub(super) fn fact_tables(text: &str) -> Vec<Map<String, Value>> {
    let mut rows = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let indent = &line[..line.len() - line.trim_start().len()];
        let Some((_, head)) = line.trim_start().split_once("[]: ") else {
            continue;
        };
        let (columns, stated) = match head.split_once("  [") {
            Some((columns, stated)) => (columns, stated.strip_suffix(']').unwrap_or(stated)),
            None => (head, ""),
        };
        let columns: Vec<&str> = columns.split(' ').collect();
        if columns.first() != Some(&"id") {
            continue;
        }
        let stated: Vec<&str> = stated.split(' ').filter(|word| !word.is_empty()).collect();
        let row_indent = format!("{indent}  ");
        while let Some(row) = lines
            .peek()
            .and_then(|row| row.strip_prefix(row_indent.as_str()))
        {
            lines.next();
            let mut fields = Map::new();
            let mut rest = row;
            for (at, column) in columns.iter().enumerate() {
                if rest.is_empty() {
                    break;
                }
                let cell = if at + 1 == columns.len() {
                    std::mem::take(&mut rest)
                } else {
                    let (cell, after) = rest.split_once(' ').unwrap_or((rest, ""));
                    rest = after;
                    cell
                };
                match cell {
                    ABSENT => {}
                    "\"\"" => {
                        fields.insert((*column).to_owned(), Value::from(""));
                    }
                    cell => {
                        fields.insert((*column).to_owned(), Value::from(cell));
                    }
                }
            }
            for pair in stated.chunks(2) {
                if let [name, value] = pair {
                    fields.insert((*name).to_owned(), Value::from(*value));
                }
            }
            rows.push(fields);
        }
    }
    rows
}
