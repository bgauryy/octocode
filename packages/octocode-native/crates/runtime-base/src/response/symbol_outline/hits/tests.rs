use super::*;
use crate::response::numbered::fixture_rows;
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
        hit_text(&rows[1]),
        Some(fixture_rows(
            "369\t    pub(super) fn row(&self) -> usize { (in 0, declares 1)"
        ))
    );
    assert_eq!(hit_text(&rows[4]), Some(fixture_rows("3\t(col 5)")));
    // A multiline hit's own last line reads as the hit's, not a declaration's.
    assert_eq!(
        hit_text(&rows[2]),
        Some(fixture_rows("7\ta\tb (in 3) (to 9)"))
    );
    // A hit is a selected row: a context row is no hit string.
    assert_eq!(hit_row(&fixture_rows("7-\tx")), None);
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
        json!({"line": 2, "column": 14, "message": "Argument of type 'x' is not assignable.", "severity": "error", "source": "ts"}),
    ] {
        assert_eq!(hit_text(&row), None, "{row}");
    }
    let mixed = [
        json!(fixture_rows("4\tlet x = 1; (in 0)")),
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

/// A hit that carries a window is the window alone: its context rows `N-`,
/// its hit rows `N:`, the hit's tags trailing its own `:` row (never the
/// window's last row), and no second line number before the window. A
/// merged window's `:` rows state its `matchedLines`, so no `lines` tag
/// repeats them.
#[test]
fn a_hit_with_a_window_is_the_window_alone_with_its_tags_on_its_hit_row() {
    let doc = json!({"line": 118, "value": "117-/// doc\n118:pub fn f() {\n119-    body", "declaration": 0});
    assert_eq!(
        hit_text(&doc).as_deref(),
        Some("117-/// doc\n118:pub fn f() { (declares 0)\n119-    body")
    );
    let merged = json!({"line": 28, "value": "27-a\n28:foo\n29-b\n30:baz", "matchedLines": [28, 30], "enclosing": [0, 1]});
    assert_eq!(
        hit_text(&merged).as_deref(),
        Some("27-a\n28:foo (in 0|1)\n29-b\n30:baz")
    );
    let spanning = json!({"line": 7, "value": "6-x\n7:a\n8:b\n9:c\n10-y", "endLine": 9});
    assert_eq!(
        hit_text(&spanning).as_deref(),
        Some("6-x\n7:a (to 9)\n8:b\n9:c\n10-y")
    );
    let bare = json!({"line": 5, "value": "4-a\n5:b\n6-"});
    assert_eq!(hit_text(&bare).as_deref(), Some("4-a\n5:b\n6-"));
    for row in [&doc, &merged, &spanning, &bare] {
        let text = hit_text(row).expect("a hit string");
        assert_eq!(hit_row(&text).as_ref(), Some(row), "{text}");
        // One number per row: no row opens with two line numbers.
        assert!(
            text.lines().all(|line| {
                crate::response::numbered::numbered_row(line)
                    .is_some_and(|row| crate::response::numbered::numbered_row(row.text).is_none())
            }),
            "{text}"
        );
    }
    // A window whose rows do not state its hit stays an object.
    for row in [
        json!({"line": 5, "value": "4-a\n5-b"}),
        json!({"line": 5, "value": "4-a\n5:looks tagged (in 3)"}),
        json!({"line": 28, "value": "27-a\n28:foo\n30:baz", "matchedLines": [28]}),
    ] {
        let text = hit_text(&row);
        assert!(
            text.as_ref()
                .is_none_or(|text| hit_row(text).as_ref() == Some(&row)),
            "{row}"
        );
    }
}

/// An lspSearch hit states its role, the other sites on its line, the
/// declaration it dispatches through and how it was found as tags, and reads
/// back field for field.
#[test]
fn a_hit_states_its_role_sites_through_and_source_as_tags() {
    let rows = [
        json!({"line": 54, "value": "    order_rows(x);", "enclosing": 0, "role": "call"}),
        json!({"line": 9, "value": "a(b(1))", "role": "call", "sites": [{"line": 9, "column": 1}, {"line": 9, "column": 3}]}),
        json!({"line": 10, "value": "x.run()", "role": "call", "through": {"symbolName": "Runner.run", "line": 3, "path": "src/r.ts"}}),
        json!({"line": 11, "value": "y.run()", "through": {"symbolName": "run", "line": 4}}),
        json!({"line": 1, "value": "import { a } from './a';", "role": "import", "source": "recoveredAlias"}),
        json!({"line": 2, "value": "w", "sites": [{"line": 2}]}),
        json!({"line": 2, "value": "a()", "enclosing": 0, "column": 10, "endColumn": 13}),
    ];
    for row in &rows {
        let text = hit_text(row).unwrap_or_else(|| panic!("a string: {row}"));
        assert!(!text.contains("more "), "{text}");
        assert_eq!(hit_row(&text).as_ref(), Some(row), "{text}");
    }
    assert_eq!(
        hit_text(&rows[0]).as_deref(),
        Some("54:    order_rows(x); (in 0, role call)")
    );
    // A site the tags cannot state keeps its object in `more`.
    let ranged =
        json!({"line": 5, "value": "v", "sites": [{"line": 5, "column": 2, "endLine": 6}]});
    let text = hit_text(&ranged).expect("a string");
    assert_eq!(hit_row(&text).as_ref(), Some(&ranged), "{text}");
}

/// A call or symbol row of a hit list (symbolName, no value) is a
/// declaration string with a span gutter, stated even on one line, so a
/// one-line span string in a hit list always reads as one; its sites, the
/// declaration they dispatch through, the parent it hangs from and its
/// source are tags.
#[test]
fn a_call_row_is_a_span_declaration_string_with_its_sites() {
    let rows = [
        json!({"symbolName": "setCommand", "kind": "function", "line": 430, "endLine": 470, "sites": [{"line": 438, "column": 5}]}),
        json!({"symbolName": "f", "kind": "method", "line": 7, "endLine": 7, "sites": [{"line": 9, "column": 1}, {"line": 12}]}),
        json!({"symbolName": "g", "kind": "function", "line": 3, "endLine": 8, "path": "src/g.rs", "sites": [{"line": 20, "column": 4, "through": {"symbolName": "Run.go", "line": 2}}], "via": {"symbolName": "h", "line": 40, "path": "src/h.rs"}, "source": "recoveredFromReferences"}),
        json!({"symbolName": "order_rows", "kind": "function", "path": "a/key_order.rs", "line": 278, "endLine": 295}),
    ];
    for row in &rows {
        let text = hit_text(row).unwrap_or_else(|| panic!("a string: {row}"));
        assert!(!text.contains("more "), "{text}");
        assert_eq!(hit_row(&text).as_ref(), Some(row), "{text}");
    }
    assert_eq!(
        hit_text(&rows[0]).as_deref(),
        Some("430-470:function setCommand (at 438:5)")
    );
    assert_eq!(
        hit_text(&rows[1]).as_deref(),
        Some("7-7:method f (at 9:1|12)")
    );
    // A row without its end has no span to state: it stays an object.
    assert_eq!(
        hit_text(&json!({"symbolName": "f", "kind": "function", "line": 7})),
        None
    );
    assert_eq!(
        hit_rows(&[json!(hit_text(&rows[0]).expect("string"))]),
        Some(vec![rows[0].clone()])
    );
}
