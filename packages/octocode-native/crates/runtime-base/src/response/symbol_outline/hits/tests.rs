use super::*;
use serde_json::json;

/// Every row a search states reads back from its string field for field;
/// a row the grammar cannot state stays an object.
#[test]
fn hit_strings_round_trip_every_field() {
    let rows = [
        json!({"line": 30, "value": "fn rows(outline: &Outline) -> Vec<Row> {"}),
        json!({"line": 369, "value": "    pub(super) fn row(&self) -> usize {", "enclosing": 0, "declaration": 1}),
        json!({"line": 7, "value": "a\tb (in 3)", "endLine": 9}),
        json!({"line": 12, "column": 4100, "value": "…window…"}),
        json!({"line": 3, "column": 5}),
        json!({"line": 3, "value": "x", "count": 4}),
        json!({"line": 28, "value": "28\tfoo\n29\tbar\n30\tbaz", "matchedLines": [29, 30], "enclosing": [0, 1]}),
        json!({"line": 1, "value": "", "enclosing": 2}),
        json!({"line": 1, "value": "(paren) line"}),
        json!({"line": 2, "value": "ends (with) parens (in x)"}),
        json!({"line": 2, "value": "v", "redacted": true}),
    ];
    for row in &rows {
        let text = hit_text(row).unwrap_or_else(|| panic!("a string: {row}"));
        assert_eq!(hit_row(&text).as_ref(), Some(row), "{text}");
    }
    assert_eq!(
        hit_text(&rows[1]).as_deref(),
        Some("369\t    pub(super) fn row(&self) -> usize { (in 0, declares 1)")
    );
    assert_eq!(hit_text(&rows[4]).as_deref(), Some("3\t(col 5)"));
}

/// A row whose string would read back otherwise stays an object, and a
/// reader takes strings and objects alike.
#[test]
fn rows_the_grammar_cannot_state_stay_objects() {
    for row in [
        json!({"line": 5, "value": "looks tagged (in 3)"}),
        json!({"line": 5, "value": "(in 3)"}),
        json!({"line": 5}),
        json!({"line": 5, "value": "x", "enclosing": [4]}),
        json!({"value": "no line"}),
    ] {
        assert_eq!(hit_text(&row), None, "{row}");
    }
    let mixed = [
        json!("4\tlet x = 1; (in 0)"),
        json!({"line": 5, "value": "(in 3)"}),
    ];
    assert_eq!(
        hit_rows(&mixed),
        Some(vec![
            json!({"line": 4, "value": "let x = 1;", "enclosing": 0}),
            json!({"line": 5, "value": "(in 3)"}),
        ])
    );
}

/// The group's units are what the string adds for its tags.
#[test]
fn tag_group_units_count_the_published_group() {
    let row = json!({"line": 9, "value": "v", "enclosing": 12, "column": 3});
    let text = hit_text(&row).expect("string");
    let bare = hit_text(&json!({"line": 9, "value": "v"})).expect("string");
    assert_eq!(
        text.len() - bare.len(),
        tag_group_units(&["in 12".len(), "col 3".len()])
    );
}
