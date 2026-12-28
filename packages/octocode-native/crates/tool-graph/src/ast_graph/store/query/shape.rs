//! What a graphQuery page states once: a symbol node's file and name, which
//! its `id` (`path#name`, a member `path#Parent.name`) already names, and
//! a value every listed row of a traversal, lookup or impact page shares.
use serde_json::{Map, Value};

/// The row values a page states once on `data` when every listed row
/// shares them; a row without one has the page's. Witness and unresolved
/// rows always state their own edge and confidence.
pub(super) const SHARED: [&str; 5] = ["kind", "edge", "depth", "confidence", "language"];

/// States `value`'s repeated facts once; `shared` moves [`SHARED`] values.
pub(super) fn state_once(value: &mut Value, shared: bool) {
    let Some(data) = value.as_object_mut() else {
        return;
    };
    for key in ["rows", "candidates", "hops"] {
        if let Some(Value::Array(items)) = data.get_mut(key) {
            items
                .iter_mut()
                .filter_map(Value::as_object_mut)
                .for_each(named_by_id);
        }
    }
    for key in ["target", "node"] {
        if let Some(Value::Object(node)) = data.get_mut(key) {
            named_by_id(node);
        }
    }
    if shared {
        state_shared(data);
    }
}

/// A symbol node without the `path` and `symbolName` its `id` states: the
/// id before `#` is the file, and its last name (after the last `.`) the
/// symbol's. A name the id does not end with stays.
fn named_by_id(node: &mut Map<String, Value>) {
    let (path_stated, name_stated) = named_by_its_id(node);
    if path_stated {
        node.shift_remove("path");
    }
    if name_stated {
        node.shift_remove("symbolName");
    }
}

/// Whether `node`'s `path` and its `symbolName` are the ones its `id`
/// names ([`named_by_id`] leaves them out).
pub(super) fn named_by_its_id(node: &Map<String, Value>) -> (bool, bool) {
    let Some((file, qualified)) = node
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.split_once('#'))
    else {
        return (false, false);
    };
    let last = qualified.rsplit('.').next().unwrap_or(qualified);
    (
        node.get("path").and_then(Value::as_str) == Some(file),
        node.get("symbolName").and_then(Value::as_str) == Some(last),
    )
}

/// Each [`SHARED`] value every one of two or more object rows states alike,
/// moved onto `data`, unless `data` states another value under that name
/// (a confidence floor the request set that the rows do not share).
fn state_shared(data: &mut Map<String, Value>) {
    let Some(Value::Array(rows)) = data.get("rows") else {
        return;
    };
    if rows.len() < 2 || !rows.iter().all(Value::is_object) {
        return;
    }
    let moved = SHARED
        .into_iter()
        .filter_map(|field| {
            let first = rows[0].get(field)?;
            rows.iter()
                .all(|row| row.get(field) == Some(first))
                .then(|| (field, first.clone()))
        })
        .filter(|(field, value)| data.get(*field).is_none_or(|stated| stated == value))
        .collect::<Vec<_>>();
    if moved.is_empty() {
        return;
    }
    if let Some(Value::Array(rows)) = data.get_mut("rows") {
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            for (field, _) in &moved {
                row.shift_remove(*field);
            }
        }
    }
    for (field, value) in moved {
        data.insert(field.to_owned(), value);
    }
}
