//! Share repeated row keys only when every row is a prefix of the same ordered
//! columns. A short row omits trailing fields. Null stays distinct from absent.
use serde_json::{Map, Value};

pub(super) fn project(data: &mut Map<String, Value>, collection: &str) {
    if data.contains_key("columns") {
        return;
    }
    let Some(rows) = data.get_mut(collection).and_then(Value::as_array_mut) else {
        return;
    };
    let Some(widest) = rows
        .iter()
        .filter_map(Value::as_object)
        .max_by_key(|r| r.len())
    else {
        return;
    };
    if widest.is_empty() {
        return;
    }
    let mut saved = 0;
    for row in &*rows {
        let Some(fields) = row.as_object() else {
            return;
        };
        if fields.is_empty() || !fields.keys().eq(widest.keys().take(fields.len())) {
            return;
        }
        saved += fields.keys().map(|k| k.len() + 3).sum::<usize>();
    }
    let cost = widest.keys().map(|k| k.len() + 3).sum::<usize>() + r#""columns":[],"#.len();
    if saved <= cost {
        return;
    }
    let columns = widest.keys().cloned().map(Value::String).collect();
    for row in rows {
        if let Value::Object(fields) = row.take() {
            *row = Value::Array(fields.into_iter().map(|(_, v)| v).collect());
        }
    }
    let rows = data.shift_remove(collection);
    data.insert("columns".into(), Value::Array(columns));
    if let Some(rows) = rows {
        data.insert(collection.into(), rows);
    }
}
