//! A row sent without its `operation`, where one operation alone takes it.
use super::super::schema_facts;
use super::{Note, read_rows_anywhere};
use crate::id::ToolId;
use serde_json::{Map, Value, json};

/// Each row of a tool that requires `operation` and lacks it, read as the one
/// operation whose form takes the row as sent
/// (`{"packageName":"zod","ecosystem":"npm"}` resolves). A row two operations
/// take, or none, stays as sent: its refusal names them. A reading that drops
/// or moves a field counts only where no operation takes the row as it is.
pub(super) fn read_implied(id: ToolId, request: &mut Value, quiet: &mut Vec<Note>) {
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(fields) = row.as_object() else {
            continue;
        };
        if fields.contains_key("operation") || !required(id) {
            continue;
        }
        let taking: Vec<(Value, bool)> = schema_facts::operations(id)
            .all
            .iter()
            .filter_map(|operation| {
                let mut named = Map::from_iter([("operation".to_owned(), json!(operation))]);
                named.extend(fields.clone());
                let named = Value::Object(named);
                let read = read_rows_anywhere(id.as_str(), id, json!({ "queries": [named] }));
                (!read.refused).then_some((named, read.said.is_empty()))
            })
            .collect();
        let whole = taking.iter().filter(|(_, whole)| *whole).count();
        let mut candidates = taking
            .into_iter()
            .filter(|(_, takes_whole)| whole == 0 || *takes_whole);
        if let (Some((named, _)), None) = (candidates.next(), candidates.next()) {
            quiet.push((Some(index), format!("operation as {}", named["operation"])));
            *row = named;
        }
    }
}

/// Whether a row of `id` must name its `operation`.
fn required(id: ToolId) -> bool {
    !schema_facts::operations(id).all.is_empty()
        && schema_facts::query_schema_value(id, None, "operation", "default").is_none()
}
