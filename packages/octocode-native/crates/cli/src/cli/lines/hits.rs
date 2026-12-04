use super::{one_line, words};
use serde_json::{Map, Value, json};

/// Each hit a row states as one numbered line (`"N\ttext"`, ghSearchCode's
/// `files[].matches`; a localSearch hit string with its tags) as the object
/// every other hit is, `{line, value, …}`, so the text prints it as it
/// printed the object; any other item as it is.
pub(super) fn hit_objects(tool: octocode_runtime_base::id::ToolId, structured: &mut Value) {
    let rows = structured.get_mut("results").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        let files = row.pointer_mut("/data/files").and_then(Value::as_array_mut);
        for file in files.into_iter().flatten() {
            let hits = file.get_mut("matches").and_then(Value::as_array_mut);
            for hit in hits.into_iter().flatten() {
                let object = hit.as_str().and_then(|item| {
                    if tool == octocode_runtime_base::id::ToolId::LocalSearch {
                        return octocode_runtime_base::response::symbol_outline::hit_row(item);
                    }
                    let (line, text) = item.split_once('\t')?;
                    Some(json!({"line": line.parse::<u64>().ok()?, "value": text}))
                });
                if let Some(object) = object {
                    *hit = object;
                }
            }
        }
    }
}

/// Span-stated file `declarations` (such as `ghSearchCode`'s `"N\tkind name (end M)"`)
/// attached to the hits they declare (`line == start`) or enclose
/// (`start <= line <= end`). Any declaration no hit line claims is returned so
/// no leaf is ever dropped.
pub(super) fn attach_span_declarations(
    matches: &mut [Value],
    declarations: Option<&Value>,
    file_matched: Option<&[u64]>,
) -> Option<Value> {
    let Some(Value::Array(items)) = declarations else {
        return declarations.cloned();
    };
    if items.is_empty() {
        return None;
    }
    if matches.is_empty() || file_matched.is_some_and(<[u64]>::is_empty) {
        return Some(Value::Array(items.clone()));
    }
    let sorted_matched = file_matched.map(|matched| {
        let mut sorted = matched.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        sorted
    });
    let mut hit_queries: Vec<(u64, usize)> = Vec::with_capacity(matches.len());
    for (match_idx, row) in matches.iter().enumerate() {
        let Some(line) = row.get("line").and_then(Value::as_u64) else {
            continue;
        };
        if sorted_matched
            .as_ref()
            .is_some_and(|matched| matched.binary_search(&line).is_err())
        {
            continue;
        }
        hit_queries.push((line, match_idx));
    }
    if hit_queries.is_empty() {
        return Some(Value::Array(items.clone()));
    }

    type EnclosingKey = (u64, std::cmp::Reverse<u64>, usize);
    let mut non_section_starts: Vec<(u64, usize)> = Vec::new();
    let mut enclosing_intervals: Vec<(u64, u64, EnclosingKey)> = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some((start, end, is_section)) = declaration_span(item) else {
            continue;
        };
        let key: EnclosingKey = (end - start, std::cmp::Reverse(start), idx);
        if is_section {
            enclosing_intervals.push((start, end, key));
        } else {
            non_section_starts.push((start, idx));
            if start < end {
                enclosing_intervals.push((start + 1, end, key));
            }
        }
    }

    non_section_starts.sort_unstable();
    enclosing_intervals.sort_unstable_by_key(|&(eff_start, _, _)| eff_start);
    hit_queries.sort_unstable_by_key(|&(line, _)| line);

    let mut used = vec![false; items.len()];
    let mut active: std::collections::BinaryHeap<std::cmp::Reverse<(EnclosingKey, u64)>> =
        std::collections::BinaryHeap::new();
    let mut cursor = 0usize;

    for &(line, match_idx) in &hit_queries {
        while cursor < enclosing_intervals.len() && enclosing_intervals[cursor].0 <= line {
            let (_, end, key) = enclosing_intervals[cursor];
            active.push(std::cmp::Reverse((key, end)));
            cursor += 1;
        }
        while active.peek().is_some_and(|top| top.0.1 < line) {
            active.pop();
        }
        let enclosing_idx = active.peek().map(|top| (top.0.0).2);
        if let Some(idx) = enclosing_idx {
            used[idx] = true;
        }

        let lo = non_section_starts.partition_point(|&(s, _)| s < line);
        let hi = lo + non_section_starts[lo..].partition_point(|&(s, _)| s == line);
        for &(_, idx) in &non_section_starts[lo..hi] {
            used[idx] = true;
        }

        if let Some(obj) = matches[match_idx].as_object_mut() {
            match hi - lo {
                0 => {}
                1 => {
                    let idx = non_section_starts[lo].1;
                    obj.insert("declaration".into(), items[idx].clone());
                }
                _ => {
                    let declared_at = non_section_starts[lo..hi]
                        .iter()
                        .map(|&(_, idx)| items[idx].clone())
                        .collect();
                    obj.insert("declaration".into(), Value::Array(declared_at));
                }
            }
            if let Some(idx) = enclosing_idx {
                obj.insert("enclosing".into(), items[idx].clone());
            }
        }
    }

    let remaining: Vec<Value> = items
        .iter()
        .zip(used)
        .filter(|(_, claimed)| !claimed)
        .map(|(item, _)| item.clone())
        .collect();
    (!remaining.is_empty()).then_some(Value::Array(remaining))
}

fn declaration_span(item: &Value) -> Option<(u64, u64, bool)> {
    match item {
        Value::String(text) => {
            let (start, rest) = text.split_once('\t')?;
            let start = start.trim_start().parse::<u64>().ok()?;
            let end = rest
                .strip_suffix(')')
                .and_then(|prefix| prefix.rsplit_once(" (end "))
                .and_then(|(_, end)| end.parse::<u64>().ok())
                .unwrap_or(start)
                .max(start);
            Some((start, end, rest.starts_with("section ")))
        }
        Value::Object(fields) => {
            let start = fields.get("line")?.as_u64()?;
            let end = fields
                .get("endLine")
                .and_then(Value::as_u64)
                .unwrap_or(start)
                .max(start);
            let is_section = fields.get("kind").and_then(Value::as_str) == Some("section");
            Some((start, end, is_section))
        }
        _ => None,
    }
}

/// Put a one-to-one set of JSON/TOML key paths on the hit lines they annotate.
/// Merged windows and split collections keep the separate line-indexed table.
pub(super) fn attach_match_keys(file: &mut Map<String, Value>, matches: &mut [Value]) {
    let Some(keys) = file.get("matchKeys").and_then(Value::as_array) else {
        return;
    };
    if keys.len() != matches.len()
        || !keys.iter().zip(matches.iter()).all(|(key, hit)| {
            key.as_object().is_some_and(|row| row.len() == 2)
                && key["keyPath"].is_string()
                && key["line"].is_u64()
                && key["line"] == hit["line"]
                && hit.get("keyPath").is_none()
        })
    {
        return;
    }
    for (hit, key) in matches.iter_mut().zip(keys) {
        hit["keyPath"] = key["keyPath"].clone();
    }
    file.shift_remove("matchKeys");
}

/// A hit value's lines with their numbers: numbered source when the query
/// asked for context (`None` when the value is not, such as a clipped
/// snippet), else the value's lines from `line`. An empty value is one empty
/// line; a `\r` stays, as rg prints it.
pub(super) fn value_lines(value: &str, line: u64, numbered: bool) -> Option<Vec<(u64, &str)>> {
    let parts = value.split('\n');
    if !numbered {
        return Some(parts.zip(line..).map(|(text, n)| (n, text)).collect());
    }
    let lines = parts
        .map(|text| {
            let (n, text) = text.split_once('\t')?;
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .then(|| n.parse().ok().map(|n| (n, text)))
                .flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    lines.iter().any(|(n, _)| *n == line).then_some(lines)
}

/// Fields a line does not show, as its `[ … ]` note; `None` when there are
/// none.
pub(super) fn annotation(fields: &Map<String, Value>) -> Option<String> {
    (!fields.is_empty()).then(|| format!("[{}]", words(fields)))
}

/// A file's heading: its path once, its own fields (`file_note`) after it,
/// a blank line before it unless it opens the output.
pub(super) fn heading(path: &str, file_note: Option<&str>, out: &mut Vec<String>) {
    if !out.is_empty() {
        out.push(String::new());
    }
    let path = one_line(path);
    out.push(match file_note {
        Some(note) if path.is_empty() => note.to_owned(),
        Some(note) => format!("{path}  {note}"),
        None => path.into_owned(),
    });
}

/// The fields every hit of a file holds as a text value (`role call`): a
/// run of hits with the same value states it once, on the first of the run.
fn run_labels(matches: &[Value]) -> Vec<String> {
    let Some(first) = matches.first().and_then(Value::as_object) else {
        return Vec::new();
    };
    first
        .keys()
        .filter(|key| !matches!(key.as_str(), "value" | "enclosing"))
        .filter(|key| {
            matches
                .iter()
                .all(|item| item.get(key.as_str()).is_some_and(Value::is_string))
        })
        .cloned()
        .collect()
}

/// The hit lines of one file. Hit lines are `matchedLines` when present,
/// else `line..=endLine`; the rest are context. Fields the line does not
/// show follow the first hit line in `[ … ]`; a text field every hit holds
/// only where its value changes ([`run_labels`]).
pub(super) fn hits(
    path: &str,
    matches: &[Value],
    numbered: bool,
    file_matched: Option<&[u64]>,
    file_note: Option<&str>,
    out: &mut Vec<String>,
) -> Option<()> {
    // With context, several displayed lines or fields of its own, as `rg --heading`:
    // the path once, then `N:text` hits and `N-text` context, a blank line
    // between files. One displayed line stays one `path:N:text` line.
    // A group without a path (inline `code`) has no name to print: its hits
    // are `N:text` lines, under its note when it has one.
    let nameless = path.is_empty();
    let has_context = numbered
        || file_matched.is_some_and(|fm| {
            matches
                .iter()
                .filter_map(|item| item.get("line").and_then(Value::as_u64))
                .any(|n| !fm.contains(&n))
        });
    let heading = nameless
        || has_context
        || matches.len() != 1
        || file_note.is_some()
        || matches
            .first()
            .and_then(|item| item.get("value"))
            .and_then(Value::as_str)
            .is_some_and(|value| value.contains('\n'));
    if heading && !(nameless && file_note.is_none()) {
        self::heading(path, file_note, out);
    }
    let path = one_line(path);
    let mut last_line: Option<u64> = None;
    let mut last_owner: Option<String> = None;
    let labels = run_labels(matches);
    let mut last_labels = Map::new();
    for item in matches {
        let item = item.as_object()?;
        let line = item.get("line")?.as_u64()?;
        let end = item
            .get("endLine")
            .and_then(Value::as_u64)
            .unwrap_or(line)
            .max(line);
        let value = item.get("value")?.as_str()?;
        let lines = value_lines(value, line, numbered)?;
        let mut extra = item.clone();
        for key in ["line", "value"] {
            extra.shift_remove(key);
        }
        for label in &labels {
            let value = extra.get(label).cloned();
            if last_labels.get(label) == value.as_ref() {
                extra.shift_remove(label);
            }
            last_labels.extend(value.map(|value| (label.clone(), value)));
        }
        let matched: Option<Vec<u64>> = extra
            .shift_remove("matchedLines")
            .and_then(|lines| serde_json::from_value(lines).ok());
        // A merged window's declarations, one per `matchedLines` entry: each
        // hit line states the declaration it belongs to.
        let owners = match (extra.get("enclosing"), &matched) {
            (Some(Value::Array(owners)), Some(_)) => {
                let owners = owners.clone();
                extra.shift_remove("enclosing");
                Some(owners)
            }
            _ => None,
        };
        let owner_of = |n: u64| {
            let at = matched.as_ref()?.iter().position(|m| *m == n)?;
            owners.as_ref()?.get(at).cloned()
        };
        let is_hit = |n: u64| match (&matched, file_matched) {
            (Some(lines), _) => lines.contains(&n),
            (None, Some(lines)) => lines.contains(&n),
            (None, None) => (line..=end).contains(&n),
        };
        // `endLine` stays a note when the printed lines stop short of it.
        if lines.last().is_some_and(|(n, _)| *n >= end) {
            extra.shift_remove("endLine");
        }
        let first = lines.first().map_or(line, |(n, _)| *n);
        // As rg: `--` separates groups only when there are context lines.
        if has_context && last_line.is_some_and(|last| first > last + 1) {
            out.push("--".into());
        }
        let mut annotated = false;
        for (n, text) in &lines {
            let hit = (!numbered && file_matched.is_none()) || is_hit(*n);
            let sep = if hit { ':' } else { '-' };
            let mut entry = if heading {
                format!("{n}{sep}{text}")
            } else {
                format!("{path}{sep}{n}{sep}{text}")
            };
            if hit && annotated && owners.is_some() {
                let mut own = Map::new();
                if let Some(owner) = owner_of(*n) {
                    own.insert("enclosing".into(), owner);
                }
                if let Some(note) = match_note(&mut own, &mut last_owner) {
                    entry.push_str("  ");
                    entry.push_str(&note);
                }
            }
            if hit && !annotated {
                annotated = true;
                if let Some(owner) = owner_of(*n) {
                    extra.insert("enclosing".into(), owner);
                }
                if let Some(note) = match_note(&mut extra, &mut last_owner) {
                    entry.push_str("  ");
                    entry.push_str(&note);
                }
            }
            out.push(entry);
        }
        last_line = has_context.then(|| lines.last().map_or(end, |(n, _)| *n));
    }
    Some(())
}

/// The declaration that encloses a hit, as its label: the declaration
/// itself (`function build_searcher 992-1016` for `{kind, symbolName, line,
/// endLine}`, or the line-first string the tool states, `992<TAB>function
/// build_searcher (end 1016)`), or `enclosing N` for an index whose
/// declarations an earlier part of the file stated. `None` for no
/// declaration and for any other shape, which prints as a field.
fn owner_label(enclosing: Option<&Value>) -> Option<String> {
    match enclosing? {
        Value::Object(enclosing) => {
            let kind = enclosing.get("kind").and_then(Value::as_str)?;
            let name = enclosing.get("symbolName").and_then(Value::as_str)?;
            if !enclosing
                .keys()
                .all(|key| matches!(key.as_str(), "kind" | "symbolName" | "line" | "endLine"))
            {
                return None;
            }
            let span = match (enclosing.get("line"), enclosing.get("endLine")) {
                (Some(start), Some(end)) => format!(" {start}-{end}"),
                (Some(start), None) => format!(" {start}"),
                _ => String::new(),
            };
            Some(format!("{} {}{span}", one_line(kind), one_line(name)))
        }
        Value::String(declaration) => Some(one_line(declaration).into_owned()),
        index @ Value::Number(_) => Some(format!("enclosing {index}")),
        _ => None,
    }
}

/// The declarations a hit declares, as `declares <label>` (labels as
/// [`owner_label`] writes them, several joined by `, `). `None` for any
/// shape that is not declarations, which prints as a field.
fn declares_label(declaration: Option<&Value>) -> Option<String> {
    let labels = match declaration? {
        Value::Array(declared) if !declared.is_empty() => declared
            .iter()
            .map(|one| owner_label(Some(one)).filter(|_| !one.is_number()))
            .collect::<Option<Vec<_>>>()?,
        one @ (Value::Object(_) | Value::String(_)) => vec![owner_label(Some(one))?],
        _ => return None,
    };
    Some(format!("declares {}", labels.join(", ")))
}

/// `[function build_searcher 992-1016]` when a hit's enclosing declaration
/// ([`owner_label`]) differs from the previous hit's in this file, then
/// `declares function run 995-1001` for the declaration the hit declares
/// ([`declares_label`]), then any other match field as words. A run of hits
/// in one declaration states it once, on its first hit; a hit outside every
/// declaration ends the run.
pub(super) fn match_note(
    extra: &mut Map<String, Value>,
    last_owner: &mut Option<String>,
) -> Option<String> {
    let mut parts = Vec::new();
    let owner = owner_label(extra.get("enclosing"));
    if let Some(owner) = &owner {
        if last_owner.as_ref() != Some(owner) {
            parts.push(owner.clone());
        }
        extra.shift_remove("enclosing");
    }
    *last_owner = owner;
    if let Some(declares) = declares_label(extra.get("declaration")) {
        parts.push(declares);
        extra.shift_remove("declaration");
    }
    if !extra.is_empty() {
        parts.push(words(&std::mem::take(extra)));
    }
    (!parts.is_empty()).then(|| format!("[{}]", parts.join(" ")))
}

#[cfg(test)]
mod tests;
