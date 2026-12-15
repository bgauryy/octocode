//! A single uninterrupted sequence of exact lines can share its coordinates.
//! On hit-only windows the jump in absolute numbers states each gap.
//! Unproven gaps, split lines and other markers keep the numbered content.
use octocode_runtime_base::response::numbered::{GAP, Mark, gutter_units, numbered_row};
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

fn project(data: &mut Map<String, Value>, read: &Value, whole_github: bool) {
    if [
        "source",
        "hits",
        "startLine",
        "endLine",
        "selectedLines",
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
    // Keep the exact lead and separator outside the source coordinates.
    // Unnumbered or malformed content still fails closed in sequence.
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
    if read.get("matchString").is_some() && rows.contains("\n--\n") {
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
        return;
    }
    if whole_github
        && preface.is_empty()
        && !data.contains_key("sources")
        && let Some(blocks) = disjoint(rows, read)
    {
        data.shift_remove("content");
        data.insert("sources".into(), Value::Array(blocks));
        return;
    }
    let Some(plan) = sequence(rows, window(data, read), !preface.is_empty()) else {
        return;
    };
    if plan.saved <= plan.overhead {
        return;
    }
    let Some(mut block) = plan.block() else {
        return;
    };
    if !preface.is_empty() {
        block.insert("preface".into(), Value::String(preface.to_owned()));
    }
    data.shift_remove("content");
    data.insert("source".into(), Value::Object(block));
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
        let (number, selected, _) = line_parts(line)?;
        if !selected || number <= previous || (previous != 0 && (number - previous > 1) != gap) {
            return None;
        }
        previous = number;
        gap = false;
        output.push_str(line);
    }
    (!gap && previous > 0).then_some(output)
}

fn line_parts(line: &str) -> Option<(u64, bool, &str)> {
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
    Some((row.line, selected, body))
}

/// The numbering contract suppresses interior empty LF rows inside a
/// window. Only restore them when a second coordinate source proves the
/// complete span. Never bridge matches, reordered reads or separate windows.
fn window(data: &Map<String, Value>, read: &Value) -> Option<(u64, u64)> {
    if read.get("matchString").is_some() || read.get("block").is_some() {
        return None;
    }
    if let Some(ranges) = read.get("ranges") {
        let [range] = ranges.as_array()?.as_slice() else {
            return None;
        };
        return Some((range["startLine"].as_u64()?, range["endLine"].as_u64()?));
    }
    if let Some(page) = data.get("pagination") {
        if page["unit"] != "lines" {
            return None;
        }
        let offset = page["offset"].as_u64()?;
        return Some((
            offset.checked_add(1)?,
            offset.checked_add(page["length"].as_u64()?)?,
        ));
    }
    Some((1, data.get("totalLines")?.as_u64()?))
}

/// A disjoint read can amortize a short first range over a longer second
/// range. Verify every requested boundary before allocating any block text.
fn disjoint(rows: &str, read: &Value) -> Option<Vec<Value>> {
    let ranges = read.get("ranges")?.as_array()?;
    if ranges.len() < 2
        || read.get("matchString").is_some()
        || read.get("block").is_some()
        || rows.ends_with("\n--\n")
    {
        return None;
    }
    let mut windows = rows.split_inclusive("\n--\n");
    let mut plans = Vec::new();
    let mut saved = 0;
    // "source":{} -> "sources":[{}] costs three bytes. Each additional
    // block's comma is covered by its removed "--\n" separator.
    let mut overhead = 3;
    let mut previous = 0;
    for range in ranges {
        let first = range["startLine"].as_u64()?;
        let last = range["endLine"].as_u64()?;
        let part = windows.next()?;
        let text = if part.ends_with("\n--\n") {
            part.strip_suffix(GAP)?
        } else {
            part
        };
        let plan = sequence(text, Some((first, last)), false)?;
        if plan.context || plan.first != first || plan.last != last || first <= previous {
            return None;
        }
        saved += plan.saved;
        overhead += plan.overhead;
        previous = last;
        plans.push(plan);
    }
    if windows.next().is_some() || saved <= overhead {
        return None;
    }
    plans
        .into_iter()
        .map(|plan| plan.block().map(Value::Object))
        .collect()
}

struct Sequence<'a> {
    content: &'a str,
    first: u64,
    last: u64,
    context: bool,
    capacity: usize,
    saved: usize,
    overhead: usize,
}

fn sequence(content: &str, span: Option<(u64, u64)>, has_preface: bool) -> Option<Sequence<'_>> {
    let (first, _, _) = line_parts(content.split_inclusive('\n').next()?)?;
    let mut expected = first;
    let mut context = false;
    let mut selected_units = 0_usize;
    let mut removed = 0;
    let mut missing = 0_usize;
    for line in content.split_inclusive('\n') {
        let (number, selected, body) = line_parts(line)?;
        missing = missing.checked_add(usize::try_from(number.checked_sub(expected)?).ok()?)?;
        context |= !selected;
        let gutter = line.len() - body.len();
        removed += gutter;
        if selected {
            selected_units += gutter;
        }
        expected = number.checked_add(1)?;
    }
    if missing > 0 && (context || span != Some((first, expected - 1))) {
        return None;
    }
    // Each restored newline costs two escaped bytes. Bound allocation
    // by the gutters it replaces even for pathological line coordinates.
    let saved = removed.checked_sub(missing.checked_mul(2)?)?;
    // Compare actual compact JSON sizes, including the key change.
    // When restoring blanks would save no more than one coordinate,
    // keep the gutters so a citation needs no manual line counting.
    let last = expected - 1;
    let mut overhead = r#""source":{"startLine":,"endLine":,"text":""}"#.len()
        - r#""content":"""#.len()
        + gutter_units(first)
        - 1
        + gutter_units(last)
        - 1;
    if has_preface {
        overhead += r#""preface":"","#.len();
    }
    if context {
        // A gutter's colon pays for the comma between selected coordinates.
        overhead += r#""selectedLines":[],"#.len() + selected_units.saturating_sub(1);
    }
    if missing > 0 {
        overhead += gutter_units(last);
    }
    Some(Sequence {
        content,
        first,
        last,
        context,
        capacity: content.len() - removed + missing,
        saved,
        overhead,
    })
}

impl Sequence<'_> {
    fn block(self) -> Option<Map<String, Value>> {
        let Self {
            content,
            first,
            last,
            context,
            capacity,
            ..
        } = self;
        let mut block = Map::new();
        block.insert("startLine".into(), first.into());
        block.insert("endLine".into(), last.into());
        let mut selected = Vec::new();
        let mut text = String::with_capacity(capacity);
        let mut next = first;
        for line in content.split_inclusive('\n') {
            let (number, hit, body) = line_parts(line)?;
            if context && hit {
                selected.push(Value::from(number));
            }
            for _ in next..number {
                text.push('\n');
            }
            next = number + 1;
            text.push_str(body);
        }
        if context {
            block.insert("selectedLines".into(), Value::Array(selected));
        }
        block.insert("text".into(), Value::String(text));
        Some(block)
    }
}
