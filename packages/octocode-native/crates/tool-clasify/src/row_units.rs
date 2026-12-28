//! How a listing names its entries, and the shapes that let a tool's rows
//! become units judged on their evidence rather than their names: a span
//! row with the lines it spans ([`span_entry`]), and a changed file split
//! into its hunks ([`hunk_rows`]); and a unit's serialized size
//! ([`serialized_chars`]). Below both `selection`, which packs and judges
//! units, and `source_capture`, which captures the rows they come from.
use octocode_runtime_base::response::numbered;
use serde_json::{Map, Value, json};

/// The name of a listing entry `<name>[/][ (<fields>)]`.
pub fn entry_name(entry: &str) -> &str {
    octocode_runtime_base::response::groups::entry_name(entry)
}

/// The first and last line an outline or span row states (`A-B:label`, or
/// `A:label` for one line) and its label. `None` for any other record.
pub fn span_of(entry: &str) -> Option<(u64, u64, &str)> {
    let (start, end, label) = numbered::span_row(entry)?;
    Some((start, end.unwrap_or(start), label))
}

/// The lines a declaration, call or hit row states and how it reads: its
/// first and last line and its label, the row as published without its
/// gutter (`function f (at 9:1)`). A row is its object (`line`, `endLine`,
/// as a tool states it before publication) or its published string.
pub fn row_span(entry: &Value) -> Option<(u64, u64, String)> {
    if let Some(text) = entry.as_str() {
        let (line, end, label) = span_of(text)?;
        return Some((line, end, label.to_owned()));
    }
    let line = entry["line"].as_u64()?;
    let end = entry["endLine"].as_u64().unwrap_or(line).max(line);
    let mut own = entry.as_object()?.clone();
    own.shift_remove("members");
    let own = Value::Object(own);
    let published = octocode_runtime_base::response::symbol_outline::hit_text(&own).or_else(|| {
        octocode_runtime_base::response::symbol_outline::outline_lines(std::slice::from_ref(&own))
            .into_iter()
            .next()
    });
    let label = published.as_deref().and_then(span_of).map_or_else(
        || own["symbolName"].as_str().unwrap_or_default().to_owned(),
        |(_, _, label)| label.to_owned(),
    );
    Some((line, end, label))
}

/// `rows` with each declaration's `members` listed after it, in order: every
/// declaration of a nested outline.
pub fn flat_rows(rows: &[Value]) -> Vec<Value> {
    let mut flat = Vec::with_capacity(rows.len());
    for row in rows {
        flat.push(row.clone());
        if let Some(members) = row["members"].as_array() {
            flat.extend(flat_rows(members));
        }
    }
    flat
}

/// A search-hit entry for the lines `first..=last` of `lines` (the file's
/// lines, 1-based), its hit at `line..=end`: what a hit unit judges is then
/// the window's text, not a name. One line is its own text; more are a
/// numbered window (`N:text` per line), which a hit reads back line by
/// line. `None` when the file does not hold the window.
pub fn span_entry(
    lines: &[&str],
    (line, end): (u64, u64),
    (first, last): (u64, u64),
) -> Option<Value> {
    let first = first.min(line);
    let last = last.max(end);
    let from = usize::try_from(first.checked_sub(1)?).ok()?;
    let to = usize::try_from(last).ok()?;
    let window = lines.get(from..to)?;
    let value = if window.len() == 1 {
        window[0].to_owned()
    } else {
        let mut value = String::new();
        for (number, text) in (first..).zip(window) {
            if !value.is_empty() {
                value.push('\n');
            }
            numbered::push_numbered(&mut value, number, text);
        }
        value
    };
    let mut entry = json!({"line": line, "value": value});
    if end > line {
        entry["endLine"] = json!(end);
    }
    Some(entry)
}

/// The hunk header a patch line opens (`@@ -a,b +c,d @@ heading`): the
/// hunk's first new-side line, or its old-side one for a removal.
fn hunk_start(header: &str) -> Option<u64> {
    let side = |sign: char| {
        header
            .split_whitespace()
            .find_map(|part| part.strip_prefix(sign))
            .and_then(|range| range.split(',').next()?.parse::<u64>().ok())
    };
    side('+').filter(|start| *start > 0).or_else(|| side('-'))
}

/// A changed file whose `patch` holds hunks, as one row per hunk: the
/// file's fields with `line`, the hunk's first line, and `patch`, the hunk
/// alone (its header included). A row names its file and line, so a hunk is
/// judged and keyed on its own. `None` when the patch opens with no hunk
/// header (a line-filtered view, a gap marker): the file stays one row.
pub fn hunk_rows(file: &Value) -> Option<Vec<Value>> {
    let patch = file["patch"].as_str()?;
    if !patch.starts_with("@@ -") {
        return None;
    }
    let mut hunks: Vec<String> = Vec::new();
    for line in patch.split_inclusive('\n') {
        match hunks.last_mut() {
            Some(hunk) if !line.starts_with("@@ -") => hunk.push_str(line),
            _ => hunks.push(line.to_owned()),
        }
    }
    let fields: Map<String, Value> = file
        .as_object()?
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "patch" | "patchPagination"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some(
        hunks
            .into_iter()
            .map(|hunk| {
                let mut row = fields.clone();
                if let Some(start) = hunk_start(hunk.lines().next().unwrap_or_default()) {
                    row.insert("line".into(), json!(start));
                }
                row.insert("patch".into(), json!(hunk.trim_end_matches('\n')));
                Value::Object(row)
            })
            .collect(),
    )
}

/// Unicode scalars of `value` serialized as JSON, counted while writing
/// instead of building the string.
pub fn serialized_chars(value: &Value) -> usize {
    struct Chars(usize);
    impl std::io::Write for Chars {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            // Every scalar has exactly one non-continuation byte.
            self.0 += bytes.iter().filter(|&&byte| byte & 0xC0 != 0x80).count();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut chars = Chars(0);
    serde_json::to_writer(&mut chars, value).map_or(0, |()| chars.0)
}
