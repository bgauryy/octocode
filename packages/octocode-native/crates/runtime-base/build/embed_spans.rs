//! Build-time byte spans and static projections for `CONTRACT_JSON` and
//! `CLI_PRESENTATION_JSON`, keeping cold tool calls off `parsed_contract()` and
//! deduplicating presentation strings in `.rodata`.

use serde_json::{Map, Value};
use std::error::Error;

use crate::{invalid, string};

/// Field name, inclusive start and exclusive end in the embedded JSON.
type FieldSpan = (String, usize, usize);

/// Single-pass byte spans of every field inside a compact JSON object, offset
/// by `base_offset` and verified to parse back to `expected` field-for-field.
pub(super) fn all_object_field_spans(
    object_text: &str,
    expected: &Map<String, Value>,
    base_offset: usize,
    label: &str,
) -> Result<Vec<FieldSpan>, Box<dyn Error>> {
    let bytes = object_text.as_bytes();
    if bytes.first() != Some(&b'{') {
        return Err(invalid(format!("{label} does not start with '{{'")));
    }
    let mut index = 1usize;
    let mut spans = Vec::with_capacity(expected.len());
    while index < bytes.len() {
        match bytes[index] {
            b'}' => break,
            b',' => index += 1,
            b'"' => {
                let key_end = skip_json_string(bytes, index, label)?;
                let key: String = serde_json::from_str(&object_text[index..key_end])?;
                if bytes.get(key_end) != Some(&b':') {
                    return Err(invalid(format!("{label} expected ':' after key {key:?}")));
                }
                let val_start = key_end + 1;
                let val_end = skip_json_value(bytes, val_start, label)?;
                let expected_val = expected
                    .get(&key)
                    .ok_or_else(|| invalid(format!("{label} has unexpected key {key:?}")))?;
                if serde_json::from_str::<Value>(&object_text[val_start..val_end])? != *expected_val
                {
                    return Err(invalid(format!(
                        "{label} span for {key:?} did not round-trip"
                    )));
                }
                spans.push((key, base_offset + val_start, base_offset + val_end));
                index = val_end;
            }
            other => {
                return Err(invalid(format!(
                    "{label} unexpected byte {other:#x} at {index}"
                )));
            }
        }
    }
    if spans.len() != expected.len() {
        return Err(invalid(format!(
            "{label} matched {} spans, expected {}",
            spans.len(),
            expected.len()
        )));
    }
    Ok(spans)
}

fn skip_json_string(bytes: &[u8], start: usize, label: &str) -> Result<usize, Box<dyn Error>> {
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => return Ok(index + 1),
            b'\\' => index += 2,
            _ => index += 1,
        }
    }
    Err(invalid(format!("{label} has unterminated JSON string")))
}

fn skip_json_value(bytes: &[u8], start: usize, label: &str) -> Result<usize, Box<dyn Error>> {
    let first = *bytes
        .get(start)
        .ok_or_else(|| invalid(format!("{label} value past end")))?;
    match first {
        b'"' => skip_json_string(bytes, start, label),
        b'{' | b'[' => {
            let mut depth = 1usize;
            let mut index = start + 1;
            while index < bytes.len() && depth > 0 {
                match bytes[index] {
                    b'"' => {
                        index = skip_json_string(bytes, index, label)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => depth -= 1,
                    _ => {}
                }
                index += 1;
            }
            if depth != 0 {
                return Err(invalid(format!("{label} unbalanced container")));
            }
            Ok(index)
        }
        _ => {
            let mut index = start;
            while index < bytes.len() && !matches!(bytes[index], b',' | b'}' | b']') {
                index += 1;
            }
            Ok(index)
        }
    }
}

/// Renders `(collections_table, linear_row_channels_table)` aligned with `tools[]`
/// (`ToolId::ALL` order), so collection and continuation checks do O(1) slice lookups.
pub(super) fn render_continuation_tables(
    contract: &Value,
    tools: &[Value],
) -> Result<(String, String), Box<dyn Error>> {
    let channels = contract
        .get("continuationChannels")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("tool contract has no continuationChannels"))?;
    let mut collections_rows = Vec::with_capacity(tools.len());
    let mut linear_rows = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = string(&tool["name"], "tool name")?;
        let entry = channels
            .get(name)
            .ok_or_else(|| invalid(format!("continuationChannels lacks {name}")))?;
        let collections = entry
            .get("collections")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid(format!("continuationChannels.{name}.collections")))?;
        let mut col_lits = Vec::with_capacity(collections.len());
        for col in collections {
            let s = string(col, "collection channel")?;
            col_lits.push(format!("{s:?}"));
        }
        collections_rows.push(format!("&[{}]", col_lits.join(", ")));

        let row = entry
            .get("row")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid(format!("continuationChannels.{name}.row")))?;
        let mut lin_lits = Vec::new();
        for (channel_name, spec) in row {
            let is_linear = spec.as_str() == Some("linear")
                || spec.get("kind").and_then(Value::as_str) == Some("linear");
            if is_linear {
                lin_lits.push(format!("{channel_name:?}"));
            }
        }
        linear_rows.push(format!("&[{}]", lin_lits.join(", ")));
    }
    Ok((collections_rows.join(", "), linear_rows.join(", ")))
}

/// Renders `CLASSIFICATION_NOTICES` pairs from `contract.classificationNotices`.
pub(super) fn render_classification_notices(contract: &Value) -> Result<String, Box<dyn Error>> {
    let notices = contract
        .get("classificationNotices")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("tool contract has no classificationNotices"))?;
    let mut out = Vec::with_capacity(notices.len());
    for (key, val) in notices {
        let text = string(val, "classificationNotice")?;
        out.push(format!("({key:?}, {text:?})"));
    }
    Ok(out.join(", "))
}

/// Renders `TOOL_QUERY_RULES` `(id, tool_field, query_field)` triples discovered
/// in the embedded contract so object validation never parses `CONTRACT_JSON`.
pub(super) fn render_tool_query_rules(contract: &Value) -> String {
    let mut rules: Vec<(String, String, String)> = Vec::new();
    collect_tool_query_rules(contract, &mut rules);
    rules
        .into_iter()
        .map(|(id, tool, query)| format!("({id:?}, {tool:?}, {query:?})"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn collect_tool_query_rules(node: &Value, rules: &mut Vec<(String, String, String)>) {
    match node {
        Value::Object(map) => {
            if let Some(rule) = map.get("x-toolQuery")
                && let (Some(id), Some(tool), Some(query)) = (
                    rule["id"].as_str(),
                    rule["tool"].as_str(),
                    rule["query"].as_str(),
                )
            {
                let triple = (id.to_owned(), tool.to_owned(), query.to_owned());
                if !rules.contains(&triple) {
                    rules.push(triple);
                }
            }
            for child in map.values() {
                collect_tool_query_rules(child, rules);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_tool_query_rules(child, rules);
            }
        }
        _ => {}
    }
}

/// Emits `present_slice(start, end)` when `value` appears verbatim in
/// `presentation_text`, avoiding duplicate `.rodata` string literals.
pub(super) fn expr_in_presentation(presentation_text: &str, value: &str) -> String {
    if !value.is_empty()
        && let Some(start) = presentation_text.find(value)
    {
        format!("present_slice({start}, {})", start + value.len())
    } else {
        format!("{value:?}")
    }
}
