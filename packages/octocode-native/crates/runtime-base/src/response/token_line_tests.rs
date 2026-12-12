//! A token line spells its row or is not written: every value it holds reads
//! back as that value, so a value no single token spells keeps the object.
use super::token_line;
use serde_json::{Value, json};

fn line(row: &Value) -> Option<String> {
    token_line("GHSA-1", row.as_object().expect("a row"), &[], "summary")
}

#[test]
fn a_row_reads_as_its_tokens_and_text() {
    let row = json!({"cves": ["CVE-1", "CVE-2"], "severity": "high", "fixed": true, "count": 2,
        "summary": "Prototype pollution: in merge"});
    assert_eq!(
        line(&row).as_deref(),
        Some(
            "GHSA-1 cves=CVE-1,CVE-2 severity=high fixed=true count=2: Prototype pollution: in merge"
        )
    );
}

/// An empty list, an empty item, a value with whitespace or ending in `:`,
/// `null` or an object has no token that reads back as itself.
#[test]
fn a_value_no_token_spells_keeps_the_object() {
    for value in [
        json!([]),
        json!([""]),
        json!(["a", ""]),
        json!(["a,b"]),
        json!("two words"),
        json!("ends:"),
        json!(""),
        json!("123"),
        json!("1.5"),
        json!("true"),
        json!("null"),
        Value::Null,
        json!({"a": 1}),
    ] {
        assert_eq!(line(&json!({ "field": value })), None, "{value}");
    }
}

/// The text after `": "` is the rest of one line: a text holding a line
/// break keeps the object.
#[test]
fn a_text_over_more_than_one_line_keeps_the_object() {
    for text in ["first\nsecond", "first\r\nsecond"] {
        assert_eq!(line(&json!({ "summary": text })), None, "{text}");
    }
}

/// A field's name is the part of its token before the first `=`: a name that
/// holds one, or that no single token spells, keeps the object. A field the
/// line leaves out, or its text, is no token.
#[test]
fn a_name_no_token_spells_keeps_the_object() {
    for name in ["is auth", "a=b", "step: 1", "step:", ""] {
        assert_eq!(line(&json!({ name: 0.9 })), None, "{name:?}");
    }
    assert_eq!(
        line(&json!({"a.b-1_c": 0.9})).as_deref(),
        Some("GHSA-1 a.b-1_c=0.9")
    );
    let row = json!({"left out": 1, "the text": "words"});
    assert_eq!(
        token_line(
            "x",
            row.as_object().expect("a row"),
            &["left out"],
            "the text"
        )
        .as_deref(),
        Some("x: words")
    );
}
