use super::number_content;
use octocode_runtime_base::response::numbered::fixture_rows;

/// `content` has one shape on every page: a walk rebuilds the whole answer.
#[test]
fn a_row_has_no_final_line_ending() {
    assert_eq!(number_content("a\n", 3, None), fixture_rows("3\ta"));
    assert_eq!(number_content("a", 3, None), fixture_rows("3\ta"));
    assert_eq!(
        number_content("a\nb\n", 3, None),
        fixture_rows("3\ta\n4\tb")
    );
}

/// A `contextLines` window states its location's own lines as selected rows
/// and the lines around them as context rows; a declaration's lines are all
/// selected.
#[test]
fn a_context_window_marks_the_lines_around_its_range() {
    assert_eq!(
        number_content("a\nb\nc\nd\n", 3, Some((4, 5))),
        fixture_rows("3-\ta\n4\tb\n5\tc\n6-\td")
    );
    assert_eq!(
        number_content("a\nb\n", 3, None),
        number_content("a\nb\n", 3, Some((3, 4)))
    );
}

/// A definition's declaration window reads as a `ranges` + `block` read of
/// its anchor: the lines of the location's own range are selected rows and
/// the lines the declaration adds around them (its doc, attributes and
/// body) context rows, so the row states one hit with its window.
#[test]
fn a_declaration_window_selects_its_anchor_and_marks_the_block_around_it() {
    use octocode_runtime_base::response::numbered::{Mark, numbered_row};
    let location = serde_json::json!({
        "uri": "file:///w/a.rs",
        "range": {"start": {"line": 2, "character": 7}, "end": {"line": 2, "character": 12}},
        "displayRange": {"startLine": 1, "endLine": 5},
        "value": "/// doc\n#[attr]\npub fn greet() {\n    1\n}"
    });
    let public = super::public_location(location);
    let value = public["value"].as_str().expect("numbered value");
    let rows = value
        .lines()
        .map(|record| numbered_row(record).expect("numbered row"))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 5, "{value}");
    let anchor = public["line"].as_u64().expect("line");
    for row in rows {
        assert_eq!(row.mark == Mark::Selected, row.line == anchor, "{value}");
    }
}
