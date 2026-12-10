//! A view keeps exactly what its shape names and reads every other shape as
//! `null`: projecting the whole document the same way gives the same value.
use super::{Shape, decode};
use serde_json::{Map, Value, json};

/// `value` projected onto `shape` the slow way: decoded whole, then cut.
fn projected(shape: Shape, value: &Value) -> Value {
    match (shape, value) {
        (Shape::Whole, value) => value.clone(),
        (Shape::Fields(fields), Value::Object(object)) => Value::Object(
            object
                .iter()
                .filter_map(|(key, value)| {
                    let (_, shape) = fields.iter().find(|(name, _)| name == key)?;
                    Some((key.clone(), projected(*shape, value)))
                })
                .collect::<Map<_, _>>(),
        ),
        (Shape::Values(shape), Value::Object(object)) => Value::Object(
            object
                .iter()
                .map(|(key, value)| (key.clone(), projected(*shape, value)))
                .collect(),
        ),
        (Shape::Each(shape), Value::Array(items)) => {
            Value::Array(items.iter().map(|item| projected(*shape, item)).collect())
        }
        _ => Value::Null,
    }
}

const FILE: Shape = Shape::Fields(&[("yanked", Shape::Whole)]);
const DOCUMENT: Shape = Shape::Fields(&[
    ("info", Shape::Whole),
    ("releases", Shape::Values(&Shape::Each(&FILE))),
    ("first", Shape::Each(&Shape::Whole)),
]);

/// A document with every shape in every place: kept fields, skipped ones,
/// and values of the wrong shape where a container is expected.
fn document() -> Value {
    json!({
        "info": {"name": "p", "nested": {"deep": [1, 2, {"x": null}]}},
        "skipped": {"big": ["a", "b", {"c": 1.5}], "n": -3},
        "releases": {
            "1.0": [{"yanked": true, "digests": {"sha256": "ab"}}, {"url": "u"}],
            "2.0": [],
            "3.0": "not files",
            "4.0": [7, null, ["x"], {"yanked": false}],
            "5.0": {"not": "an array"},
        },
        "first": [{"a": 1}, "two", 3, true, null],
        "trailing": [[[]]],
    })
}

#[test]
fn a_view_keeps_what_its_shape_names_and_reads_other_shapes_as_null() {
    let whole = document();
    let body = serde_json::to_vec(&whole).expect("document");
    let view = decode(DOCUMENT, &body).expect("a view");
    assert_eq!(view, projected(DOCUMENT, &whole));
    assert!(view.get("skipped").is_none() && view.get("trailing").is_none());
    assert_eq!(view["releases"]["1.0"], json!([{"yanked": true}, {}]));
    assert_eq!(view["releases"]["3.0"], Value::Null);
    for (shape, wrong) in [
        (DOCUMENT, json!([1, 2])),
        (DOCUMENT, json!("text")),
        (Shape::Each(&FILE), json!({"a": 1})),
        (Shape::Values(&FILE), json!(12)),
    ] {
        let body = serde_json::to_vec(&wrong).expect("body");
        assert_eq!(decode(shape, &body), Some(Value::Null), "{wrong}");
    }
}

#[test]
fn a_body_that_is_not_one_json_value_has_no_view() {
    for body in [&b"{"[..], b"{} {}", b"", b"nope"] {
        assert_eq!(decode(DOCUMENT, body), None, "{body:?}");
    }
    assert_eq!(decode(Shape::Whole, b" {\"a\":1} "), Some(json!({"a": 1})));
}
