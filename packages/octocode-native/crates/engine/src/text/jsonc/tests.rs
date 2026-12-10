use super::{parse_jsonc, strip_jsonc};
use serde_json::json;

#[test]
fn parses_line_and_block_comments_and_trailing_commas() {
    let input = "\u{feff}{\n  // line comment\n  \"include\": [\n    \"src/**/*.ts\", /* block */\n  ],\n  \"compilerOptions\": {\n    \"strict\": true, // trailing comma before comment\n  },\n}";
    let parsed = parse_jsonc(input).expect("valid jsonc");
    assert_eq!(
        parsed,
        json!({
            "include": ["src/**/*.ts"],
            "compilerOptions": { "strict": true }
        })
    );
}

#[test]
fn preserves_comment_markers_and_commas_inside_strings() {
    let input = r#"{
        "url": "https://example.com//path/*not-a-comment*/",
        "escaped": "quote \" // still string /* still string */ [1,]",
        "arr": ["a,", "b//c", "d/*e*/",],
    }"#;
    let parsed = parse_jsonc(input).expect("valid jsonc");
    assert_eq!(parsed["url"], "https://example.com//path/*not-a-comment*/");
    assert_eq!(
        parsed["escaped"],
        r#"quote " // still string /* still string */ [1,]"#
    );
    assert_eq!(parsed["arr"], json!(["a,", "b//c", "d/*e*/"]));
}

#[test]
fn strip_jsonc_handles_unterminated_comments_and_multibyte_chars_safely() {
    let stripped = strip_jsonc("{\"k\": \"é\\\"//x\", /* unterminated");
    assert!(stripped.contains("\"é\\\"//x\""));
    assert_eq!(parse_jsonc("{ not valid json"), None);
    assert_eq!(parse_jsonc(""), None);
}
