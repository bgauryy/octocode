//! A read served minified says so (`minified: true`), and a `matchString`
//! read is minified only while every match stays as the source has it: a
//! match minifying would drop, respace or create serves the exact text.
use super::super::*;
use octocode_contract_types::LocalFetchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::response::numbered::{fixture_rows, span_row};
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Value, json};
use std::path::Path;

/// A Rust file with comments on their own lines and after code: minifying
/// it keeps documentation, drops other comments and the spaces after commas, and its lines keep their
/// source numbers.
const SOURCE: &str = "\
//! Crate docs mention parse_config.

/// Parses the config file.
pub fn parse_config(path: &str, strict: bool) -> Config {
    let text = read(path); // read it
    build(text, strict)
}

pub fn other() {
    // TODO: remove other
    parse_config(\"a\", true);
}
";
const PATH: &str = "/fixture/lib.rs";

fn read(fields: Value) -> Value {
    let mut query = json!({"path": PATH});
    query
        .as_object_mut()
        .expect("object")
        .extend(fields.as_object().expect("fields").clone());
    let query: LocalFetchQuery = serde_json::from_value(query).expect("query");
    let row = process_fetched_content(
        &query,
        SOURCE.as_bytes(),
        Path::new(PATH),
        &SourceFacts::default(),
        &ContentSecurity::new(),
        &NeverCancel,
    );
    serde_json::to_value(&row).expect("serialize")
}

fn content(row: &Value) -> &str {
    row["content"].as_str().unwrap_or_default()
}

/// The exact text of source line `line`, as an exact row holds it: the
/// line as is, its number in `sourceLineRanges`.
fn exact_line(line: usize) -> String {
    format!("{}\n", SOURCE.lines().nth(line - 1).expect("line"))
}

#[test]
fn a_minified_row_says_so_and_states_no_view() {
    let row = read(json!({"view": "compact"}));
    assert_eq!(row["minified"], json!(true), "{row}");
    assert!(row.get("view").is_none(), "{row}");
    assert!(row.get("viewFallback").is_none(), "{row}");
    assert!(!content(&row).contains("TODO"), "{row}");
    assert!(
        content(&row)
            .lines()
            .filter_map(span_row)
            .any(|(_, _, text)| text == "build(text,strict)"),
        "{row}"
    );
}

#[test]
fn an_exact_row_states_neither_flag_nor_view() {
    let row = read(json!({"view": "content"}));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(row.get("view").is_none(), "{row}");
    assert_eq!(content(&row), SOURCE, "{row}");
}

#[test]
fn a_text_minifying_cannot_shrink_is_served_exact_and_unflagged() {
    let path = "/fixture/data.json";
    let source = "{\n  \"a\": 1,\n  \"b\": [1, 2]\n}\n";
    let query: LocalFetchQuery =
        serde_json::from_value(json!({"path": path, "view": "compact"})).expect("query");
    let row = serde_json::to_value(process_fetched_content(
        &query,
        source.as_bytes(),
        Path::new(path),
        &SourceFacts::default(),
        &ContentSecurity::new(),
        &NeverCancel,
    ))
    .expect("serialize");
    assert!(row.get("minified").is_none(), "{row}");
    assert!(row.get("viewFallback").is_none(), "{row}");
    assert!(content(&row).contains("\"b\": [1, 2]"), "{row}");
}

#[test]
fn a_minified_match_read_keeps_each_match_as_the_source_has_it() {
    let row = read(json!({"view": "compact", "matchString": ["build"]}));
    assert_eq!(row["minified"], json!(true), "{row}");
    assert_eq!(
        content(&row),
        fixture_rows("6\tbuild(text,strict)\n"),
        "{row}"
    );
}

#[test]
fn a_match_inside_a_comment_serves_the_exact_text() {
    let row = read(json!({"view": "compact", "matchString": ["TODO"]}));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(content(&row).contains(&exact_line(10)), "{row}");
}

#[test]
fn a_line_whose_comment_repeats_its_match_serves_the_exact_text() {
    // Line 5 holds `read` in code and in its comment: minified, one is gone.
    let row = read(json!({"view": "compact", "matchString": ["read("]}));
    assert_eq!(row["minified"], json!(true), "code only: {row}");
    let row = read(json!({"view": "compact", "matchString": ["read"]}));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(content(&row).contains(&exact_line(5)), "{row}");
}

#[test]
fn a_match_minifying_would_respace_serves_the_exact_text() {
    let row = read(json!({"view": "compact", "matchString": ["text, strict"]}));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(content(&row).contains(&exact_line(6)), "{row}");
}

#[test]
fn a_match_minifying_would_create_serves_the_exact_text() {
    // `text,strict` is in no source line; minified, line 6 would show it.
    let row = read(json!({"view": "compact", "matchString": ["build", "text,strict"]}));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(content(&row).contains(&exact_line(6)), "{row}");
}

#[test]
fn a_regex_on_indentation_serves_the_exact_text() {
    let row = read(json!({
        "view": "compact", "matchString": ["^\\s+let"], "regexEngine": "rust"
    }));
    assert!(row.get("minified").is_none(), "{row}");
    assert!(content(&row).contains(&exact_line(5)), "{row}");
}

#[test]
fn a_minified_match_read_keeps_doc_context_and_the_match_line() {
    let row = read(json!({
        "view": "compact", "matchString": ["fn parse_config"],
        "contextLines": {"before": 1, "after": 1}
    }));
    assert_eq!(row["minified"], json!(true), "{row}");
    assert!(content(&row).contains(&exact_line(3)), "{row}");
    assert!(
        content(&row).contains(&fixture_rows(
            "4\tpub fn parse_config(path: &str,strict: bool)"
        )),
        "{row}"
    );
}

#[test]
fn a_minified_block_read_keeps_the_declaration_without_its_comments() {
    let row = read(json!({
        "view": "compact", "matchString": ["fn other"], "block": true
    }));
    assert_eq!(row["minified"], json!(true), "{row}");
    assert!(!content(&row).contains("TODO"), "{row}");
    assert!(
        content(&row).contains(&fixture_rows("11\tparse_config(\"a\",true);")),
        "{row}"
    );
}

#[test]
fn a_minified_match_read_that_finds_nothing_says_the_exact_source_was_searched() {
    let row = read(json!({"view": "compact", "matchString": ["absent_name"]}));
    let hints = row["hints"].to_string();
    assert!(hints.contains("unminified"), "{row}");
    // An exact read of the same miss says nothing of minifying.
    let row = read(json!({"view": "content", "matchString": ["absent_name"]}));
    assert!(!row["hints"].to_string().contains("unminified"), "{row}");
}

#[test]
fn a_minified_match_read_names_the_lines_it_matched() {
    let row = read(json!({
        "view": "compact", "matchString": ["build"],
        "contextLines": {"before": 2, "after": 1}
    }));
    assert_eq!(row["minified"], json!(true), "{row}");
    assert_eq!(row["matchedLines"], json!([6]), "{row}");
}

/// A compact block read served exact says so in `viewFallback`: the
/// declaration it asked for is whole, but not minified. A compact read that
/// is no block keeps saying it by stating no `minified`.
#[test]
fn a_compact_block_served_exact_says_so() {
    let path = "/fixture/data.json";
    let source = "{\n  \"a\": 1,\n  \"b\": [1, 2]\n}\n";
    let row = |fields: Value| {
        let mut query = json!({"path": path, "view": "compact"});
        query
            .as_object_mut()
            .expect("object")
            .extend(fields.as_object().expect("fields").clone());
        let query: LocalFetchQuery = serde_json::from_value(query).expect("query");
        serde_json::to_value(process_fetched_content(
            &query,
            source.as_bytes(),
            Path::new(path),
            &SourceFacts::default(),
            &ContentSecurity::new(),
            &NeverCancel,
        ))
        .expect("serialize")
    };
    let block = row(json!({"ranges": [{"startLine": 2, "endLine": 2}], "block": true}));
    assert!(block.get("minified").is_none(), "{block}");
    assert_eq!(block["viewFallback"]["requested"], "compact", "{block}");
    assert_eq!(block["viewFallback"]["applied"], "content", "{block}");
    let matched = row(json!({"matchString": ["\"a\""], "block": true}));
    assert_eq!(matched["viewFallback"], block["viewFallback"], "{matched}");
    let plain = row(json!({"ranges": [{"startLine": 2, "endLine": 2}]}));
    assert!(plain.get("viewFallback").is_none(), "{plain}");
}

#[test]
fn a_block_reports_match_changes_only_when_compaction_would_change_a_hit() {
    let row = read(json!({"view": "compact", "matchString": ["TODO"], "block": true}));
    assert_eq!(row["viewFallback"]["reason"], super::EXACT_MATCHES, "{row}");
    assert!(content(&row).contains(&exact_line(10)), "{row}");
}
