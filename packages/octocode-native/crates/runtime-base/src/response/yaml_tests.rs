//! The YAML view's forms. Each case is the rule a YAML reader applies: a
//! string it could read as another type or as syntax is quoted, and a block
//! keeps every character. Each case is one a YAML 1.2 or 1.1 reader (js-yaml,
//! eemeli `yaml`, PyYAML, libyaml) was seen to read back differently, or the
//! form that rule protects.
use super::*;
use serde_json::json;

/// The text after `key: ` in the document of `{"key": value}`.
fn after_key(value: Value) -> String {
    let document = yaml(&json!({ "key": value }));
    document
        .strip_prefix("key:")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap_or_else(|| panic!("one key: {document}"))
        .to_owned()
}

#[test]
fn a_string_another_type_could_read_is_quoted() {
    for text in [
        "true",
        "False",
        "yes",
        "No",
        "on",
        "OFF",
        "y",
        "N",
        "null",
        "~",
        "12",
        "0x1f",
        "1e5",
        "2026-12-03",
        "1:20",
        "+1",
        ".5",
        "-1",
        ".inf",
        "-.inf",
        ".NaN",
        "<<",
        "=",
        "",
    ] {
        let written = after_key(json!(text));
        assert!(
            written.starts_with(" '") || written.starts_with(" \""),
            "{text:?} as {written:?}"
        );
    }
}

#[test]
fn a_string_syntax_could_read_is_quoted() {
    for text in [
        "- item",
        "-x",
        "? key",
        ": value",
        "key: value",
        "ends:",
        "a #comment",
        "#tag",
        "&anchor",
        "*alias",
        "!tag",
        "|block",
        ">folded",
        "'single",
        "\"double",
        "%directive",
        "@at",
        "`tick",
        "[list",
        "{map",
        " leading",
        "trailing ",
        "tab\there",
        "---",
        "...",
    ] {
        let written = after_key(json!(text));
        assert!(
            written.starts_with(" '") || written.starts_with(" \""),
            "{text:?} as {written:?}"
        );
    }
}

#[test]
fn an_ordinary_string_stays_plain() {
    for text in [
        "src/lib.rs",
        ".github/workflows/ci.yml",
        "localFetch",
        "a line, with [brackets] and {braces}",
        "url:https://example.com",
        "C#",
        "naïve ✓",
    ] {
        assert_eq!(after_key(json!(text)), format!(" {text}"));
    }
}

#[test]
fn a_quote_is_doubled_in_single_quotes_and_a_control_is_escaped() {
    assert_eq!(after_key(json!("- it's")), " '- it''s'");
    assert_eq!(after_key(json!("a\u{7}b")), " \"a\\u0007b\"");
    assert_eq!(
        after_key(json!("line\u{2028}break")),
        " \"line\\u2028break\""
    );
    assert_eq!(after_key(json!("bom\u{feff}")), " \"bom\\ufeff\"");
    assert_eq!(after_key(json!("back\\slash \"q\"")), " back\\slash \"q\"");
    assert_eq!(after_key(json!("\"q\" \\")), " '\"q\" \\'");
}

#[test]
fn a_multi_line_string_is_a_literal_block_of_its_lines() {
    let text = "fn main() {\n    println!(\"a: b # c\");\n\n}";
    assert_eq!(
        after_key(json!(text)),
        " |-\n  fn main() {\n      println!(\"a: b # c\");\n\n  }"
    );
    // Clip: one final newline; keep: every final newline.
    assert_eq!(after_key(json!("a\nb\n")), " |\n  a\n  b");
    assert_eq!(after_key(json!("a\nb\n\n")), " |+\n  a\n  b\n");
}

#[test]
fn a_block_states_its_indentation_when_the_first_line_would_mislead() {
    assert_eq!(
        after_key(json!("  indented\nnext")),
        " |2-\n    indented\n  next"
    );
    assert_eq!(after_key(json!("\tTab\nnext")), " |2-\n  \tTab\n  next");
    assert_eq!(after_key(json!("\nafter blank")), " |2-\n\n  after blank");
}

#[test]
fn a_string_a_block_cannot_hold_is_double_quoted() {
    assert_eq!(after_key(json!("crlf\r\nline")), " \"crlf\\r\\nline\"");
    assert_eq!(after_key(json!("\n\n")), " \"\\n\\n\"");
    assert_eq!(after_key(json!("nul\u{0}\nx")), " \"nul\\u0000\\nx\"");
}

#[test]
fn nesting_follows_the_tree_in_key_order() {
    let tree = json!({
        "results": [
            {"status": "hasResults", "data": {"path": "a.rs", "lines": [1, 2, 3]}},
            {"status": "empty"}
        ],
        "z": {},
        "a": [],
        "rows": [["x"], [{"k": 1}]],
        "none": null
    });
    assert_eq!(
        yaml(&tree),
        "results:\n- status: hasResults\n  data:\n    path: a.rs\n    lines: [1, 2, 3]\n- status: empty\nz: {}\na: []\nrows:\n- [x]\n-\n  - k: 1\nnone: null\n"
    );
}

#[test]
fn a_flow_list_holds_only_short_one_line_scalars() {
    assert_eq!(
        after_key(json!(["a, b", "c:d", 1, true])),
        " ['a, b', 'c:d', 1, true]"
    );
    let long: Vec<String> = (0..40).map(|n| format!("item{n}")).collect();
    assert!(after_key(json!(long)).starts_with("\n- item0\n"));
    assert!(after_key(json!(["one\ntwo"])).starts_with("\n- |-\n  one\n  two"));
}

#[test]
fn a_block_in_a_sequence_and_a_compact_mapping_indents_under_its_owner() {
    assert_eq!(
        yaml(&json!([{"patch": " lead\nx"}, "\tt\ny"])),
        "- patch: |2-\n     lead\n    x\n- |2-\n  \tt\n  y\n"
    );
}

#[test]
fn a_key_is_quoted_by_the_same_rules_and_a_long_key_is_explicit() {
    assert_eq!(
        yaml(&json!({"yes": 1, "0": 2, "a: b": 3})),
        "'yes': 1\n'0': 2\n'a: b': 3\n"
    );
    let key = "k".repeat(IMPLICIT_KEY_BYTES + 1);
    assert_eq!(
        yaml(&json!({ key.clone(): 1 })),
        format!("? \"{key}\"\n: 1\n")
    );
}

#[test]
fn numbers_and_scalars_keep_their_json_text() {
    let document = yaml(&json!({"i": -3, "f": 1.5, "b": false, "s": "1.5"}));
    assert_eq!(document, "i: -3\nf: 1.5\nb: false\ns: '1.5'\n");
}

#[test]
fn a_string_a_number_pattern_could_read_is_quoted() {
    for text in [".", "._1", ".e5", "e5", "E0425", "+e5", "1_000", "-e-3"] {
        let written = after_key(json!(text));
        assert!(written.starts_with(" '"), "{text:?} as {written:?}");
    }
    for text in ["e", "error", "E0425x", ".github", "v1.5", "e5e5"] {
        assert_eq!(after_key(json!(text)), format!(" {text}"));
    }
}

#[test]
fn a_flow_list_quotes_a_question_mark() {
    assert_eq!(after_key(json!(["colou?r", "x"])), " ['colou?r', x]");
    assert_eq!(after_key(json!("colou?r")), " colou?r");
}

#[test]
fn a_float_has_a_point_and_a_signed_exponent() {
    for (value, written) in [
        (1e-7, " 1.0e-7"),
        (1e21, " 1.0e+21"),
        (2.5e-8, " 2.5e-8"),
        (1.5, " 1.5"),
        (100.0, " 100.0"),
    ] {
        assert_eq!(after_key(json!(value)), written);
    }
    assert_eq!(after_key(json!(10_u64)), " 10");
    assert_eq!(after_key(json!(-3_i64)), " -3");
}

#[test]
fn a_block_of_only_space_lines_is_quoted() {
    for text in [" \n", "\n ", "   \n   \n", "  \n\n", "\n \n", "\t\n"] {
        assert!(after_key(json!(text)).starts_with(" \""), "{text:?}");
    }
}

#[test]
fn a_key_long_as_written_is_explicit() {
    let quotes = "'".repeat(IMPLICIT_KEY_BYTES / 2 + 1);
    assert!(yaml(&json!({ quotes: 1 })).starts_with("? \""));
    let emoji = "😀".repeat(IMPLICIT_KEY_BYTES / 4 + 1);
    assert!(yaml(&json!({ emoji: 1 })).starts_with("? \""));
}
