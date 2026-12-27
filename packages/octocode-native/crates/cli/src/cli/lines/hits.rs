use super::printable::one_line;
use super::text::words;
use serde_json::{Map, Value, json};

/// Decode the complete line list by reference. One invalid entry must
/// never shift the positions of the remaining hits or their owners.
pub(super) fn matched_lines(lines: &Value) -> Option<Vec<u64>> {
    serde::Deserialize::deserialize(lines).ok()
}

/// Each hit a row states as one numbered line (`"N:text"`, ghSearchCode's
/// `files[].matches`, `"N-text"` for a context line; a localSearch,
/// structureSearch or lspSearch hit string with its tags, an lspSearch call or
/// symbol row's span string) as the object every other hit is, `{line,
/// value, …}`, so the text prints it as it printed the object; any other
/// item as it is. Where the marks set context lines apart, the file's hit
/// lines are its `matchedLines` (the listed `N:` lines first, then those the
/// row states it left unlisted), as the text prints a file's hits from it.
pub(super) fn hit_objects(tool: octocode_runtime_base::id::ToolId, structured: &mut Value) {
    use octocode_runtime_base::id::ToolId;
    use octocode_runtime_base::response::numbered::{Mark, numbered_row};
    use octocode_runtime_base::response::symbol_outline::hit_row;
    let tagged = matches!(
        tool,
        ToolId::LocalSearch | ToolId::StructureSearch | ToolId::LspSearch
    );
    let rows = structured.get_mut("results").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        // A workspace symbol answer's rows, flat on the row.
        let flat = row
            .pointer_mut("/data/matches")
            .and_then(Value::as_array_mut);
        for hit in flat.into_iter().flatten().filter(|_| tagged) {
            if let Some(object) = hit.as_str().and_then(hit_row) {
                *hit = object;
            }
        }
        let files = row.pointer_mut("/data/files").and_then(Value::as_array_mut);
        for file in files.into_iter().flatten() {
            let mut selected = Vec::new();
            let mut context = false;
            let hits = file.get_mut("matches").and_then(Value::as_array_mut);
            for hit in hits.into_iter().flatten() {
                let object = hit.as_str().and_then(|item| {
                    if tagged {
                        return hit_row(item);
                    }
                    let row = numbered_row(item)?;
                    match row.mark {
                        Mark::Selected => selected.push(row.line),
                        Mark::Context => context = true,
                    }
                    Some(json!({"line": row.line, "value": row.text}))
                });
                if let Some(object) = object {
                    *hit = object;
                }
            }
            // The listed hits, then any the row states beside them (a cut
            // row's `matchedLines` names only the hits it leaves unlisted):
            // the text sets each listed line apart by the reply's own mark
            // and still names every unlisted hit.
            if context && let Some(file) = file.as_object_mut() {
                selected.dedup();
                let stated = file.get("matchedLines").and_then(Value::as_array);
                let unlisted = stated
                    .into_iter()
                    .flatten()
                    .filter(|line| line.as_u64().is_none_or(|line| !selected.contains(&line)));
                let lines: Vec<Value> = selected
                    .iter()
                    .map(|line| json!(line))
                    .chain(unlisted.cloned())
                    .collect();
                file.insert("matchedLines".into(), Value::Array(lines));
            }
        }
    }
}

/// Span-stated file `declarations` (such as `ghSearchCode`'s `"N-M:kind name"`)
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

/// For rows that name their enclosing declarations by index: a hit row with
/// no `declaration` of its own takes the one non-section declaration that
/// starts on its line (`line == start`). A line that starts several, or that
/// another row shows too, names by index what each row declares
/// (`octocode_runtime_base::response::hoist`), so a row without one declares
/// none. `referenced` marks the declarations an index already named; any
/// declaration neither claims is returned, so none is dropped.
pub(super) fn attach_declared_lines(
    matches: &mut [Value],
    declarations: Option<&Value>,
    file_matched: Option<&[u64]>,
    mut referenced: Vec<bool>,
) -> Option<Value> {
    let Some(Value::Array(items)) = declarations else {
        return None;
    };
    referenced.resize(items.len(), false);
    let mut starts: Vec<(u64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            let (start, _, is_section) = declaration_span(item)?;
            (!is_section).then_some((start, idx))
        })
        .collect();
    starts.sort_unstable();
    let mut showing = std::collections::HashMap::<u64, usize>::new();
    for line in matches.iter().filter_map(|row| row["line"].as_u64()) {
        *showing.entry(line).or_default() += 1;
    }
    for row in matches.iter_mut() {
        let Some(line) = row.get("line").and_then(Value::as_u64) else {
            continue;
        };
        if row.get("declaration").is_some()
            || file_matched.is_some_and(|matched| !matched.contains(&line))
        {
            continue;
        }
        let lo = starts.partition_point(|&(start, _)| start < line);
        let hi = lo + starts[lo..].partition_point(|&(start, _)| start == line);
        if hi - lo != 1 || showing.get(&line) != Some(&1) {
            continue;
        }
        let idx = starts[lo].1;
        // A hit sits in the declaration its `in` names, so it does not
        // declare it, though that declaration opens on the hit's line.
        let inside = |item: &Value| match row.get("enclosing") {
            Some(Value::Array(named)) => named.contains(item),
            Some(named) => named == item,
            None => false,
        };
        if inside(&items[idx]) {
            continue;
        }
        if let Some(object) = row.as_object_mut() {
            referenced[idx] = true;
            object.insert("declaration".into(), items[idx].clone());
        }
    }
    let remaining: Vec<Value> = items
        .iter()
        .zip(referenced)
        .filter(|(_, claimed)| !claimed)
        .map(|(item, _)| item.clone())
        .collect();
    (!remaining.is_empty()).then_some(Value::Array(remaining))
}

fn declaration_span(item: &Value) -> Option<(u64, u64, bool)> {
    match item {
        Value::String(text) => {
            // `"N-M:kind name"` over several lines, `"N:kind name"` on one.
            let (start, end, rest) =
                octocode_runtime_base::response::numbered::span_row(text.trim_start())?;
            Some((start, end.unwrap_or(start), rest.starts_with("section ")))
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
            octocode_runtime_base::response::numbered::numbered_row(text)
                .map(|row| (row.line, row.text))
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
fn run_labels(matches: &[Value]) -> Vec<&str> {
    if matches.len() < 2 {
        return Vec::new();
    }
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
        .map(String::as_str)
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
    let mut previous: Option<&Map<String, Value>> = None;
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
        // Borrow the source and merged owners. Only fields that reach the
        // annotation need an owned copy, including labels that changed.
        let matched = item.get("matchedLines").and_then(matched_lines);
        let owners = match (item.get("enclosing"), &matched) {
            (Some(Value::Array(owners)), Some(_)) => Some(owners),
            _ => None,
        };
        let mut extra = Map::new();
        for (key, field) in item {
            match key.as_str() {
                "line" | "value" | "matchedLines" => continue,
                "enclosing" if owners.is_some() => continue,
                // Keep the span when the printed lines stop short of it.
                "endLine" if lines.last().is_some_and(|(n, _)| *n >= end) => continue,
                label
                    if labels.contains(&label)
                        && previous.and_then(|row| row.get(label)) == Some(field) =>
                {
                    continue;
                }
                _ => {
                    extra.insert(key.clone(), field.clone());
                }
            }
        }
        previous = Some(item);
        let owner_of = |n: u64| {
            let at = matched.as_ref()?.iter().position(|m| *m == n)?;
            owners.as_ref()?.get(at).cloned()
        };
        let is_hit = |n: u64| match (&matched, file_matched) {
            (Some(lines), _) => lines.contains(&n),
            (None, Some(lines)) => lines.contains(&n),
            (None, None) => (line..=end).contains(&n),
        };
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
/// endLine}`, or the line-first string the tool states, `992:function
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

/// Each published folder group of a listing (`{"<folder>/": [entries]}`,
/// entry path = folder + name: structureSearch, ghStructure) as the
/// `{dir, files}` group the text prints a heading and its entries from, so
/// text lays it out as it laid out every group; any other item as it is.
pub(super) fn folder_groups(structured: &mut Value) {
    let rows = structured.get_mut("results").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        let files = row.pointer_mut("/data/files").and_then(Value::as_array_mut);
        for item in files.into_iter().flatten() {
            let Some(group) = item.as_object() else {
                continue;
            };
            let mut members = group.iter();
            let (Some((folder, Value::Array(entries))), None) = (members.next(), members.next())
            else {
                continue;
            };
            let Some(dir) = folder.strip_suffix('/') else {
                continue;
            };
            let dir = if dir.is_empty() { "/" } else { dir };
            *item = json!({"dir": dir, "files": entries.clone()});
        }
    }
}

/// Files grouped by folder of which some state a `matchCount`, with that
/// count on every file: one that leaves it out holds as many references as
/// the lines it lists (the contract omits a count equal to theirs), so the
/// files print as one table. Files that all leave it out stay without.
fn count_beside_counts(files: &mut [Value]) {
    fn entries(files: &mut [Value]) -> impl Iterator<Item = &mut Map<String, Value>> {
        files
            .iter_mut()
            .flat_map(|item| match item.get("dir") {
                Some(_) => item["files"]
                    .as_array_mut()
                    .map(|entries| entries.iter_mut().collect::<Vec<_>>())
                    .unwrap_or_default(),
                None => vec![item],
            })
            .filter_map(Value::as_object_mut)
    }
    if !files.iter().any(|item| item.get("dir").is_some())
        || !entries(files).any(|file| file.contains_key("matchCount"))
    {
        return;
    }
    for file in entries(files) {
        let lines = file.get("matchedLines").and_then(Value::as_array);
        if let Some(count) = lines.map(Vec::len)
            && !file.contains_key("matchCount")
        {
            file.insert("matchCount".into(), count.into());
        }
    }
}

/// Each count or files view entry string of a search (`"<path> (<count>[,
/// terms A|B][, lines A|B])"`, flat or in a `{dir, files}` group) as the
/// object the text prints a file from (`{path, matchCount, …}`, `{name, …}`
/// in a group), its count named as the view of the row's own query names it
/// (`view_of`; `countLines`: lines), whichever rows share its page. Files
/// grouped by folder without counts print as a listing
/// ([`super::listing::listing`]), a file alone in its folder as that
/// folder's group of one.
pub(super) fn summary_objects(
    tool: octocode_runtime_base::id::ToolId,
    view_of: &dyn Fn(&Map<String, Value>) -> Option<String>,
    listing_row: &dyn Fn(&Map<String, Value>) -> bool,
    structured: &mut Value,
) {
    use octocode_runtime_base::id::ToolId;
    use octocode_runtime_base::response::groups::rows_of_summaries;
    if !matches!(
        tool,
        ToolId::LocalSearch | ToolId::StructureSearch | ToolId::LspSearch
    ) {
        return;
    }
    let object = |text: &str, named: bool, count_key: &str| -> Option<Value> {
        let mut row = rows_of_summaries(&[Value::from(text)]).pop()?;
        let fields = row.as_object_mut()?;
        if let Some(count) = fields.shift_remove("matchCount") {
            fields.insert(count_key.into(), count);
        }
        if named && let Some(path) = fields.shift_remove("path") {
            fields.insert("name".into(), path);
        }
        Some(row)
    };
    let rows = structured.get_mut("results").and_then(Value::as_array_mut);
    // A listing's entries state their own fields, not a count.
    for row in rows
        .into_iter()
        .flatten()
        .filter(|row| row.as_object().is_none_or(|row| !listing_row(row)))
    {
        let view = row.as_object().and_then(view_of);
        let count_key = if view.as_deref() == Some("countLines") {
            "matchedLineCount"
        } else {
            "matchCount"
        };
        let files = row.pointer_mut("/data/files").and_then(Value::as_array_mut);
        for item in files.into_iter().flatten() {
            if let Some(text) = item.as_str() {
                if let Some(read) = object(text, false, count_key) {
                    *item = read;
                }
                continue;
            }
            // A group's entry with counts as its object; a bare name stays the
            // name the text prints, as a tool's group states it.
            let entries = item.get_mut("files").and_then(Value::as_array_mut);
            for entry in entries.into_iter().flatten() {
                if let Some(read) = entry
                    .as_str()
                    .filter(|text| text.ends_with(')'))
                    .and_then(|text| object(text, true, count_key))
                {
                    *entry = read;
                }
            }
        }
        if tool == ToolId::LspSearch
            && let Some(files) = row.pointer_mut("/data/files").and_then(Value::as_array_mut)
        {
            count_beside_counts(files);
        }
        // Files grouped by folder with no counts print as a listing does: a
        // file alone in its folder (a flat row beside the groups) is that
        // folder's group of one, one `dir/name` line.
        if let Some(files) = row.pointer_mut("/data/files").and_then(Value::as_array_mut)
            && files.iter().any(|item| item.get("dir").is_some())
            && files.iter().all(|item| {
                item.get("files")
                    .and_then(Value::as_array)
                    .is_none_or(|entries| entries.iter().all(Value::is_string))
            })
        {
            for item in files.iter_mut() {
                let lone = item
                    .as_object()
                    .filter(|row| row.len() == 1)
                    .and_then(|row| row.get("path"))
                    .and_then(Value::as_str)
                    .map(octocode_runtime_base::response::groups::split);
                if let Some((dir, name)) = lone {
                    *item = serde_json::json!({"dir": dir, "files": [name]});
                }
            }
        }
    }
}
