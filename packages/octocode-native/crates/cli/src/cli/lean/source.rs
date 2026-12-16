//! Numbered reads keep the rows the CLI prints: every row states its own
//! source line, so an agent cites a line by its number and never counts.
//! Only zero-context hit windows drop their `--` separators, as the jump in
//! absolute numbers states each gap; everything else stays verbatim.
use octocode_runtime_base::response::numbered::{GAP, Mark, numbered_row};
use serde_json::{Map, Value};

#[cfg(test)]
mod github_tests;
#[cfg(test)]
mod tests;

pub(super) fn github(data: &mut Map<String, Value>, read: &Value, complete: bool) {
    let whole = complete
        && !["pagination", "partialReasons", "terminalLimit", "isPartial"]
            .iter()
            .any(|key| data.contains_key(*key));
    project(data, read, whole);
}

pub(super) fn group(data: &mut Map<String, Value>, read: &Value) {
    project(data, read, false);
}

/// Only a hit read separated into windows changes shape: its rows move to
/// `hits` without the `--` lines, and a complete GitHub read's hit index to
/// `scopes`. Every row keeps its own line number.
fn project(data: &mut Map<String, Value>, read: &Value, whole_github: bool) {
    if read.get("matchString").is_none()
        || [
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
    if let Some(hits) = sparse_hits(lead, rows, read) {
        if let Some(scopes) = scopes {
            data.insert("scopes".into(), Value::String(scopes.to_owned()));
        }
        data.shift_remove("content");
        data.insert("hits".into(), Value::String(hits));
    }
}

/// The inverse inserts GAP before each jump after the preface. A jump
/// without GAP can mean suppressed blank lines, so keep it verbatim.
fn sparse_hits(preface: &str, rows: &str, read: &Value) -> Option<String> {
    if read.get("matchString")?.as_array()?.is_empty()
        || read.get("block").is_some_and(|block| block != false)
        || read
            .get("contextLines")
            .is_some_and(|context| context["before"] != 0 || context["after"] != 0)
    {
        return None;
    }
    // Reject context and block reads before reserving a second page-sized buffer.
    let mut output = String::with_capacity(preface.len() + rows.len() - GAP.len());
    output.push_str(preface);
    let mut previous = 0;
    let mut gap = false;
    for line in rows.split_inclusive('\n') {
        if line == GAP {
            if previous == 0 || gap {
                return None;
            }
            gap = true;
            continue;
        }
        let (number, selected) = line_parts(line)?;
        if !selected || number <= previous || (previous != 0 && (number - previous > 1) != gap) {
            return None;
        }
        previous = number;
        gap = false;
        output.push_str(line);
    }
    (!gap && previous > 0).then_some(output)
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
