//! A source line that reads like a window separator (`--`, an omission
//! marker) is a row: the content view holds raw lines, so a separator is
//! where the read put one, never a line's text.
use crate::source_view::SourceFacts;
use crate::source_view::process_fetched_content;
use octocode_contract_types::LocalFetchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Value, json};
use std::path::Path;

fn read(source: &str, fields: Value) -> Value {
    let path = "/fixture/strict.lua";
    let mut query = json!({"path": path, "view": "content"});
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
}

const MARKER_LINES: &str = "--\nlocal x = 1\n... [lines 1-2 not requested] ...\n--\n";

#[test]
fn a_whole_read_keeps_every_line_that_reads_like_a_separator() {
    let row = read(MARKER_LINES, json!({}));
    assert_eq!(row["content"], json!(MARKER_LINES), "{row}");
    assert_eq!(row["pagination"]["length"], json!(4), "{row}");
    assert_eq!(row["returnedLines"], json!(4), "{row}");
}

#[test]
fn a_range_read_keeps_a_first_line_that_reads_like_a_separator() {
    let row = read(
        MARKER_LINES,
        json!({"ranges": [{"startLine": 3, "endLine": 4}]}),
    );
    assert_eq!(
        row["content"],
        json!("... [lines 1-2 not requested] ...\n--\n"),
        "{row}"
    );
    assert_eq!(row["pagination"]["total"], json!(2), "{row}");
}

#[test]
fn a_match_read_returns_every_matched_line_that_reads_like_a_separator() {
    let source = "--\nlocal x = 1\n-- note\nlocal y = 2\n--\n";
    let row = read(source, json!({"matchString": ["--"]}));
    // Three hit rows, one occurrence each: the rows state the count.
    assert!(row.get("selectedMatchCount").is_none(), "{row}");
    assert_eq!(
        row["sourceLineRanges"],
        json!([{"line": 1, "endLine": 1}, {"line": 3, "endLine": 3}, {"line": 5, "endLine": 5}]),
        "{row}"
    );
    // Pages count source rows; `returnedLines` counts the view lines shown,
    // the two gap markers between them included.
    assert_eq!(row["pagination"]["total"], json!(3), "{row}");
    assert_eq!(row["returnedLines"], json!(5), "{row}");
    let content = row["content"].as_str().expect("content");
    assert_eq!(
        content,
        "--\n... [line 2 not requested] ...\n-- note\n... [line 4 not requested] ...\n--\n",
        "{row}"
    );
}

#[test]
fn line_pages_of_such_lines_rebuild_the_source_once() {
    let source: String = (0..30)
        .map(|at| {
            if at % 3 == 0 {
                "--\n".to_owned()
            } else {
                format!("line {at}\n")
            }
        })
        .collect();
    let mut rebuilt = String::new();
    let mut offset = 0;
    loop {
        let row = read(
            &source,
            json!({"limit": 7, "readProgress": {"unit": "lines", "offset": offset}}),
        );
        rebuilt.push_str(row["content"].as_str().expect("content"));
        match row["pagination"]["hasMore"].as_bool() {
            Some(true) => offset += row["pagination"]["length"].as_u64().expect("length"),
            _ => break,
        }
    }
    assert_eq!(rebuilt, source);
}
