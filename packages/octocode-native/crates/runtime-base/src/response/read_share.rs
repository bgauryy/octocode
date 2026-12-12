//! Source line pages share one response window. Each source row is first
//! read with an equal share of what the envelope leaves ([`row_window`]), and
//! the reader cuts its line page so the whole row, as published, fits that
//! share: it counts each line as it publishes (`LineBudget::rendered`: JSON
//! escaping, UTF-16, its own line's gutter and a window separator as one
//! `--` line, [`super::numbered::row_units`]), measures the row's skeleton
//! ([`published_chars`]) and cuts again when the row is wider. A byte page, a
//! one-line page or a completed ranked row without a replay plan remains
//! indivisible; one source line may itself exceed the share.
//!
//! Rows that [`fill_together`] then fill the page like water: a row that
//! finishes under its share leaves the rest to the rows still reading, which
//! are cut again from their kept views with the wider share ([`widened`]),
//! until no row still reading would gain. The rows still reading continue in
//! one call, which fills its page the same way, so a batch never takes more
//! calls than the rows' pages packed one after another.

use crate::id::ToolId;
use octocode_engine::json_size::{string_body_units, utf16_units};
use serde_json::{Value, json};

/// The response chars each row of a `tool` call of `rows` rows may take
/// from a `page`-char response: an equal share of what the envelope leaves
/// (the tools that cut their own windows fit the share exactly, as the row
/// publishes).
pub fn row_window(tool: ToolId, page: usize, rows: usize) -> usize {
    (rows_room(tool, page, rows) / rows.max(1)).max(1)
}

/// The response chars the `rows` rows of a `tool` call share of a
/// `page`-char response: what the envelope around their `data` leaves.
pub fn rows_room(tool: ToolId, page: usize, rows: usize) -> usize {
    page.saturating_sub(frame_chars(tool, rows))
}

/// Whether the rows of one `tool` call fill the response page together
/// ([`widened`]) and continue together: rows that read sources, read again
/// with a wider share at no provider request (`ToolId::rereads_free`). A
/// row a provider judges is never read again (`reads_again`).
#[must_use]
pub fn fill_together(tool: ToolId) -> bool {
    tool.reads_source() && tool.rereads_free()
}

/// Whether a source row's page ends before its read does: it continues its
/// own walk (`next.nextPage`).
#[must_use]
pub fn reads_on(row: &Value) -> bool {
    row.pointer("/next/nextPage").is_some()
}

/// One row of a batch that fills its page together, as last read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filled {
    /// Response chars of the row's `data` ([`published_chars`]).
    pub chars: usize,
    /// The row reads on ([`reads_on`]) and may be read again (`reads_again`).
    pub open: bool,
}

/// The share the open rows of `rows` read with next: what the settled rows
/// leave of the `room` the batch shares, split evenly among the open rows.
/// `None` when no row is open or none would read more than the `share` it
/// read with: water fills the page until the rows still reading gain nothing.
#[must_use]
pub fn widened(room: usize, share: usize, rows: &[Filled]) -> Option<usize> {
    let open = rows.iter().filter(|row| row.open).count();
    if open == 0 {
        return None;
    }
    let settled = rows
        .iter()
        .filter(|row| !row.open)
        .map(|row| row.chars)
        .fold(0usize, usize::saturating_add);
    let wider = room.saturating_sub(settled) / open;
    (wider > share).then_some(wider)
}

/// Response chars around the `data` of `rows` result rows: the envelope and
/// each row's own wrapper (`{"index":…,"data":…}` and the comma between
/// rows), measured on that envelope with empty data.
fn frame_chars(tool: ToolId, rows: usize) -> usize {
    let rows = rows.max(1);
    let frame = super::rows::envelope(
        tool,
        (0..rows)
            .map(|index| super::rows::result_row(index, json!({}), None))
            .collect(),
    );
    // Each empty `data` is `{}`, which the row's own data replaces.
    utf16_units(&frame).unwrap_or(0).saturating_sub(2 * rows)
}

/// What a source read's row takes in a response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    /// Response chars of the row's `data`.
    pub row: usize,
    /// Of those, the chars of its `content` text (inside the quotes).
    pub text: usize,
}

/// Response chars of a source read's native `row` once published: its notices placed, its lines numbered, its complete blocks dropped, and each
/// call it continues by naming the cursor publication issues for it (the
/// same length as every issued cursor). The skeleton is `row - text`.
pub fn published_chars(row: &Value) -> Published {
    // Fast path for the common source-read row: measure numbered `content`
    // arithmetically in UTF-16 code units without cloning the `content` string
    // or allocating a formatted numbered copy.
    if let Some(map) = row.as_object()
        && let Some(content) = map.get("content").and_then(Value::as_str)
    {
        let measure = super::numbered::measure_read_row(row);
        let text = measure
            .numbered_text_units
            .unwrap_or_else(|| string_body_units(content));
        let mut skeleton = serde_json::Map::with_capacity(map.len());
        // What the row leads with rides in its `content` once published,
        // ahead of its lines behind one gap line; the key never publishes
        // (`numbered::number_read_row`).
        let mut lead = 0;
        for (key, value) in map {
            if key == super::numbered::OUTLINE {
                if let Some(outline) = value.as_str() {
                    lead = string_body_units(outline) + string_body_units(super::numbered::GAP);
                    if !outline.is_empty() && !outline.ends_with('\n') {
                        lead += string_body_units("\n");
                    }
                }
                continue;
            }
            if measure.drop_source_line_ranges && key == "sourceLineRanges" {
                continue;
            }
            if measure.drop_window_fields
                && matches!(key.as_str(), "startLine" | "endLine" | "returnedLines")
            {
                continue;
            }
            if measure.drop_matched_lines && key == "matchedLines" {
                continue;
            }
            if key == "content" {
                skeleton.insert(key.clone(), Value::String(String::new()));
            } else {
                skeleton.insert(key.clone(), value.clone());
            }
        }
        let mut staged = json!({"results":[{"index":0,"data":Value::Object(skeleton)}]});
        super::notices::place(&mut staged, "results");
        super::pages::publish_rows(&mut staged);
        let data = &mut staged["results"][0]["data"];
        as_cursors(data);
        let walk = extract_linear_walk_chars(data);
        let text = text + lead;
        return Published {
            row: utf16_units(data).unwrap_or(0) + text + walk,
            text,
        };
    }

    let mut staged = json!({"results":[{"index":0,"data":row}]});
    super::notices::place(&mut staged, "results");
    let data = &mut staged["results"][0]["data"];
    super::numbered::number_read_row(data);
    super::pages::publish_rows(&mut staged);
    let data = &mut staged["results"][0]["data"];
    as_cursors(data);
    let walk = extract_linear_walk_chars(data);
    Published {
        row: utf16_units(data).unwrap_or(0) + walk,
        text: data["content"].as_str().map_or(0, string_body_units),
    }
}

/// Response chars a source read's published row ([`published_chars`])
/// loses when a fresh request's first page drops the members that repeat
/// its `query` ([`super::pages::drop_echoes`]): the room its rows take
/// beside their share on that page, counted in the unit they fill it in.
#[must_use]
pub fn echo_chars(tool: ToolId, row: &Value, query: &Value) -> usize {
    super::pages::without_echoes(tool, row, query).map_or(0, |kept| {
        published_chars(row)
            .row
            .saturating_sub(published_chars(&kept).row)
    })
}

/// Response chars of `tool`'s native result row `row` (its `data`) once
/// published, as the response pager counts it: its guidance kept as its
/// type keeps it, its notices placed, its source lines numbered, its blocks
/// published, what its hoist plan states once stated
/// ([`super::hoist::apply_on`]), each call it
/// continues by naming the cursor publication issues for it, and its own
/// page walk stated as the reply's `next`. The one measure a tool that cuts
/// its own windows fits its row's share with: a window counted in any other
/// unit splits a row the page holds, or cuts one short.
pub fn published_row_chars(tool: ToolId, row: &Value) -> usize {
    let mut staged =
        json!({"results":[super::rows::result_row(0, row.clone(), row["status"].as_str())]});
    // The row's guidance as its type keeps it: an evidence row's hints and
    // advisory leads go, and no producer's mark is served.
    super::workflow_lead::retain_guidance(tool, &mut staged, &Value::Null);
    super::notices::place(&mut staged, "results");
    let data = &mut staged["results"][0]["data"];
    if tool.reads_source() {
        super::numbered::number_read_row(data);
    }
    super::pages::publish_rows(&mut staged);
    let data = &mut staged["results"][0]["data"];
    if let Some(data) = data.as_object_mut() {
        super::hoist::apply_on(tool, data);
    }
    as_cursors(data);
    let walk = extract_linear_walk_chars(data);
    utf16_units(data).unwrap_or(0) + walk
}

/// Remove the row's own page walk (`next.nextPage`) and return the UTF-16
/// chars it adds when served as the envelope's `next`.
fn extract_linear_walk_chars(data: &mut Value) -> usize {
    let mut walk = 0;
    if let Some(next) = data.get_mut("next").and_then(Value::as_object_mut)
        && let Some(call) = next.shift_remove(super::continuations::LINEAR_WALK)
    {
        walk = utf16_units(&call).unwrap_or(0) + super::continuations::RESPONSE_NEXT.len() + 4;
        if next.is_empty()
            && let Some(data) = data.as_object_mut()
        {
            data.shift_remove("next");
        }
    }
    walk
}

/// Response chars of `page`, an envelope of native rows, as it is served:
/// its blocks published (`pages::publish_rows`: no `hasMore`, no
/// `countScope`, a `total` only when exact) and the rows' page walks stated
/// once, as the reply's `next`. What a tool that cuts its own page to the
/// response window measures its skeleton with.
pub fn served_page_chars(mut page: Value) -> usize {
    super::pages::publish_rows(&mut page);
    let mut walk = None;
    for row in page
        .get_mut("results")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(data) = row.get_mut("data").and_then(Value::as_object_mut) else {
            continue;
        };
        let Some(next) = data.get_mut("next").and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(call) = next.shift_remove(super::continuations::LINEAR_WALK) {
            walk.get_or_insert(call);
        }
        if next.is_empty() {
            data.shift_remove("next");
        }
    }
    if let Some(call) = walk {
        page[super::continuations::RESPONSE_NEXT] = call;
    }
    utf16_units(&page).unwrap_or(0)
}

/// Each executable call under `value` with the input publication gives it:
/// its cursor ([`super::continuations`]); a related call keeps its input.
fn as_cursors(value: &mut Value) {
    match value {
        Value::Object(object) => {
            let call = object.contains_key("tool")
                && object.contains_key("input")
                && object
                    .get("kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind != "related");
            if call {
                object.insert(
                    "input".into(),
                    json!({"cursor": super::cursor::issued::placeholder()}),
                );
                return;
            }
            object.values_mut().for_each(as_cursors);
        }
        Value::Array(items) => items.iter_mut().for_each(as_cursors),
        _ => {}
    }
}

fn line_chars(line: &str, gutter: usize) -> usize {
    string_body_units(line) + gutter
}

/// Response chars of numbered source `text` from a source of `total_lines`
/// lines: each line's JSON text and its gutter, as wide as the widest line
/// number's ([`super::numbered::gutter_units`]).
pub fn text_chars(text: &str, total_lines: usize) -> usize {
    let gutter =
        super::numbered::gutter_units(u64::try_from(total_lines.max(1)).unwrap_or(u64::MAX));
    text.split_inclusive('\n')
        .map(|line| line_chars(line, gutter))
        .sum()
}

/// Serialized source row cost including the line gutters added at publication.
pub fn row_chars(row: &serde_json::Value) -> usize {
    let numbered = row
        .get("contentView")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|view| view != "none")
        || row
            .pointer("/pagination/unit")
            .and_then(serde_json::Value::as_str)
            == Some("bytes");
    let gutter = if numbered {
        0
    } else {
        super::numbered::gutter_units(row["totalLines"].as_u64().unwrap_or(0).max(1))
    };
    let lines = row["content"]
        .as_str()
        .map_or(0, |text| text.split_inclusive('\n').count());
    utf16_units(row).unwrap_or(0) + lines * gutter
}

#[cfg(test)]
mod tests;
