use super::written_range;
use serde_json::{Value, json};

fn read(ends: [&str; 2], text: &str) -> Option<Value> {
    let schema = json!({"type": "object", "properties": {ends[0]: {}, ends[1]: {}}});
    written_range(&schema, &json!(text))
}

#[test]
fn a_count_range_reads_with_both_ends_included() {
    for (text, range) in [
        (">500", json!({"min": 501})),
        (">=500", json!({"min": 500})),
        ("< 10", json!({"max": 9})),
        ("<=10", json!({"max": 10})),
        ("10..50", json!({"min": 10, "max": 50})),
        ("10..*", json!({"min": 10})),
        ("*..50", json!({"max": 50})),
    ] {
        assert_eq!(read(["min", "max"], text), Some(range), "{text}");
    }
}

#[test]
fn a_date_range_reads_as_whole_days() {
    for (text, range) in [
        (">=2025-01-01", json!({"from": "2025-01-01"})),
        (">2024-12-31", json!({"from": "2025-01-01"})),
        ("<2025-03-01", json!({"to": "2025-02-28"})),
        (
            "2025-01-01..2025-02-01",
            json!({"from": "2025-01-01", "to": "2025-02-01"}),
        ),
        (
            ">=2025-01-01T10:00:00Z",
            json!({"from": "2025-01-01T10:00:00Z"}),
        ),
    ] {
        assert_eq!(read(["from", "to"], text), Some(range), "{text}");
    }
}

/// What has no one reading stays for the refusal to explain.
#[test]
fn a_text_without_one_reading_is_no_range() {
    for text in ["500", ">10k", "", "..", "*..*", "<0", "many"] {
        assert_eq!(read(["min", "max"], text), None, "{text}");
    }
    for text in [
        "2025-01-01",
        ">2025-01-01T10:00:00Z",
        "2025-02-30..2025-03-01",
        ">=soon",
    ] {
        assert_eq!(read(["from", "to"], text), None, "{text}");
    }
    assert_eq!(read(["startLine", "endLine"], "1..5"), None);
}
