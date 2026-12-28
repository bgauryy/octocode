//! The positions a match row is built with and does not state: a lean row's
//! start column (kept only where it tells rows apart) and clip mark, and
//! each capture's column. Every text of a row is the source as written at
//! the row's own place.
use serde_json::Value;

/// Lean rows retain a start column when multiple matches start on their line,
/// or their line is read in byte windows.
/// Expanded rows keep their own range; each capture keeps its text and line
/// ([`drop_capture_columns`]). The header text already marks clipping.
pub(super) fn drop_placing_positions(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(drop_placing_positions),
        Value::Object(fields) => {
            for row in fields
                .get_mut("matches")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
            {
                let shares_line = octocode_tools_shared::same_line::take_mark(row);
                row.remove(super::matches::WINDOWED);
                if super::matches::is_lean(row) {
                    if !shares_line {
                        row.remove("column");
                    }
                    row.remove("clipped");
                }
                drop_capture_columns(row);
            }
            fields.values_mut().for_each(drop_placing_positions);
        }
        _ => {}
    }
}

/// A match row's captures as a reader reads them: one on a single line
/// states its text and line, without the column that placed it. One that
/// spans lines repeats lines of the row's `value`, so it states its span
/// there instead of its text: `line`, `column`, `endLine` and `endColumn`
/// (one-based UTF-16, end exclusive), as does one holding a line too long
/// for a row, which the row's read delivers.
pub(super) fn drop_capture_columns(row: &mut serde_json::Map<String, Value>) {
    for capture in row
        .get_mut("metavarRanges")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|ranges| ranges.values_mut())
        .filter_map(Value::as_array_mut)
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let span = capture
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| text.contains('\n'))
            .zip(capture.get("line").and_then(Value::as_u64))
            .filter(|_| capture.get("column").is_some_and(Value::is_u64))
            .map(|(text, line)| {
                let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
                let breaks = count(text.matches('\n').count());
                let last = text.rsplit('\n').next().unwrap_or_default();
                (
                    line.saturating_add(breaks),
                    count(last.encode_utf16().count()).saturating_add(1),
                )
            });
        match span {
            Some((end_line, end_column)) => {
                capture.remove("text");
                capture.insert("endLine".into(), Value::from(end_line));
                capture.insert("endColumn".into(), Value::from(end_column));
            }
            // A capture the row's read delivers states its span already.
            None if !capture.contains_key("text") => {}
            None => {
                capture.remove("column");
            }
        }
    }
}
