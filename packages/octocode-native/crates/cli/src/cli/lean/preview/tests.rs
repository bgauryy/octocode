use super::project;
use serde_json::{Value, json};

fn preview(question: &str) -> Value {
    json!({"preview":{
        "selection":{
            "resources":{
                "one":{"tool":"localFetch","query":{"path":"a"}},
                "two":{"tool":"localFetch","query":{"path":"b"}}
            },
            "captured":{
                "two":{"context":"b","content":{"units":{"u":{"text":"b"}}},"question":question},
                "one":{"context":"a","content":{"units":{"u":{"text":"a"}}},"question":question}
            }
        },
        "destinations":[{"provider":"classification"}],
        "requestsPlanned":1,
        "redaction":"redacted"
    },"warnings":["notice"]})
}

const QUESTION: &str = "  Is the target the same as the quoted \"λ\"?\n";

#[test]
fn complete_captures_decode_exactly_despite_different_key_order() {
    let mut page = preview(QUESTION);
    let original = page.clone();
    project(page.as_object_mut().unwrap());
    assert!(page.to_string().len() < original.to_string().len());
    let selection = page["preview"]["selection"].as_object_mut().unwrap();
    let shared = selection.shift_remove("shared").unwrap();
    assert_eq!(shared, json!({"question":QUESTION}));
    for capture in selection["captured"].as_object_mut().unwrap().values_mut() {
        assert!(capture.get("question").is_none());
        capture["question"] = shared["question"].clone();
    }
    assert_eq!(page, original);
}

fn unchanged(mut page: Value) {
    let expected = page.clone();
    project(page.as_object_mut().unwrap());
    assert_eq!(page, expected);
}

#[test]
fn partial_mixed_and_ambiguous_captures_stay_local() {
    for question in ["", "  ", "brief", "                                  "] {
        unchanged(preview(question));
    }
    for (pointer, replacement) in [
        ("/captured/two/question", json!(QUESTION.trim())),
        ("/captured/two/question", Value::Null),
        ("/captured/two/content", Value::Null),
        ("/captured/one/context", json!({})),
        ("/resources/one", Value::Null),
        ("/resources", json!({"one":{}, "other":{}})),
        ("/captured", json!([])),
    ] {
        let mut page = preview(QUESTION);
        *page["preview"]["selection"].pointer_mut(pointer).unwrap() = replacement;
        unchanged(page);
    }
    for pointer in ["/resources", "/captured", "/resources/one", "/captured/one"] {
        let mut page = preview(QUESTION);
        let object = page["preview"]["selection"].pointer_mut(pointer).unwrap();
        object.as_object_mut().unwrap().clear();
        unchanged(page);
    }
    let mut singleton = preview(QUESTION);
    for key in ["resources", "captured"] {
        singleton["preview"]["selection"][key]
            .as_object_mut()
            .unwrap()
            .shift_remove("one");
        unchanged(singleton.clone());
    }
    let mut missing = preview(QUESTION);
    missing["preview"]["selection"]["captured"]["one"]
        .as_object_mut()
        .unwrap()
        .shift_remove("question");
    unchanged(missing);
    let mut collision = preview(QUESTION);
    collision["preview"]["selection"]["shared"] = Value::Null;
    unchanged(collision);
    let mut extra = preview(QUESTION);
    extra["preview"]["selection"]["captured"]["one"]["unknown"] = json!(true);
    unchanged(extra);
}
