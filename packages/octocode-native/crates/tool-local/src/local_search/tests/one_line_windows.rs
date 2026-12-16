//! A hit whose context window is the hit line alone is a row like any hit
//! without context: its text, with no gutter of its own.
use super::*;

/// The `value` of every match row of a one-file search.
fn values_of(row: &serde_json::Value) -> Vec<String> {
    row["files"][0]["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|found| read_value(found, ""))
        .collect()
}

#[test]
fn a_hit_with_no_neighbour_to_show_is_the_line_alone() {
    // Lines 1 and 3 hit; with context 0 around a hit alone, each window is
    // one line, in the same form a read without context states.
    let files = [("a.txt", "alpha only\n")];
    let bare = search_fixture(
        &files,
        ls_query(serde_json::json!({"matchString": ["alpha"]}), None),
    );
    let windowed = search_fixture(
        &files,
        ls_query(
            serde_json::json!({"matchString": ["alpha"], "contextLines": {"before": 2, "after": 2}}),
            None,
        ),
    );
    assert_eq!(values_of(&windowed), values_of(&bare), "{windowed}");
    for value in values_of(&windowed) {
        assert!(
            !value.starts_with("1:"),
            "no gutter on a one-line window: {value}"
        );
    }
}
