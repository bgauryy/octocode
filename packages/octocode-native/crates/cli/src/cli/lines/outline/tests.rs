use super::super::render;
use octocode_runtime_base::id::ToolId;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

/// Every string and number leaf of `value`; a page's offset 0 is stated
/// by the page's count reading without `after`.
fn leaves(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, value)| {
                !(*key == "offset" && **value == 0 && super::super::text::is_page(fields))
            })
            .for_each(|(_, value)| leaves(value, out)),
        Value::Array(items) => items.iter().for_each(|item| leaves(item, out)),
        Value::String(text) => out.extend(text.split('\n').map(str::to_owned)),
        Value::Number(number) => out.push(number.to_string()),
        _ => {}
    }
}

#[test]
fn count_lines_name_each_terms_count() {
    let counts = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "matchCount": 11,
                        "terms": ["planChunks", "a, b"],
                        "files": [
                            {"path": "a.mjs", "matchCount": 10, "termCounts": [0, 10]},
                            {"path": "b.mjs", "matchCount": 1, "termCounts": [1, 0]}
                        ]
                    }
                }
            ]
        }"#,
    );
    let asked = json_fixture(
        r#"{
            "queries": [
                {
                    "path": ".",
                    "matchString": ["planChunks", "a, b"],
                    "view": "countMatches"
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LocalSearch, &counts, &asked, None).expect("lines");
    // Every count is a named field: `path:N` is only ever a line. The terms
    // stand above the counts they order, quoted, since a pattern may hold a
    // comma or a space.
    assert_eq!(
        lines.out,
        "# terms: [\"planChunks\",\"a, b\"]\na.mjs  [matchCount 10 termCounts 0,10]\nb.mjs  [matchCount 1 termCounts 1,0]"
    );
    assert!(!lines.notes.contains("terms"), "{}", lines.notes);
}

#[test]
fn a_tool_without_a_line_format_prints_every_field_as_text() {
    let fetched = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "path": "README.md",
                        "content": "1\t# Title\n2\t\n3\tbody, with: colons",
                        "totalLines": 120,
                        "pagination": {"unit": "lines", "offset": 0, "length": 3},
                        "matchedLines": [1, 3],
                        "hints": ["Read on with next.nextPage."],
                        "empty": "",
                        "symbols": [{"name": "Title", "line": 1, "doc": "two words"}],
                        "next": {
                            "nextPage": {
                                "tool": "localFetch",
                                "input": {"cursor": "issued-page"}
                            }
                        }
                    }
                }
            ]
        }"#,
    );
    // The content as published: its hits `N:`, its context `N-`.
    let rows = |template: &str| octocode_runtime_base::response::numbered::fixture_rows(template);
    let mut fetched = fetched;
    fetched["results"][0]["data"]["content"] =
        rows("1\t# Title\n2-\t\n3\tbody, with: colons").into();
    let lines = render(ToolId::LocalFetch, &fetched, &json!({}), None).expect("text");
    assert_eq!(
        lines.out,
        [
            "path: README.md",
            "content: |",
            rows("1\t# Title").as_str(),
            rows("2-\t").as_str(),
            rows("3\tbody, with: colons").as_str(),
            "totalLines: 120",
            "matchedLines: 1, 3",
            "empty: \"\"",
            "symbols[]: name line doc",
            "  Title 1 two words",
            "# pagination: lines 1-3",
            "# hints: Read on with next.nextPage.",
            "# next.nextPage: octocode-mcp localFetch '{\"cursor\":\"issued-page\"}'",
        ]
        .join("\n")
    );
    assert_eq!(lines.notes, "");
}

#[test]
fn every_tool_prints_text_and_loses_no_leaf() {
    let deep = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "repositories": [
                            {
                                "owner": "o",
                                "repo": "r",
                                "topics": ["a b", "c"],
                                "stars": 3,
                                "nested": {"list": [[1, 2], ["x\ny"]], "deep": {"k": "two words"}}
                            }
                        ],
                        "pagination": {
                            "unit": "items",
                            "offset": 0,
                            "length": 1,
                            "total": 4}
                    }
                }
            ]
        }"#,
    );
    let mut expected = Vec::new();
    leaves(&deep["results"][0]["data"], &mut expected);
    for tool in ToolId::ALL {
        let Some(lines) = render(tool, &deep, &json!({}), None) else {
            continue;
        };
        for leaf in &expected {
            assert!(
                lines.out.contains(leaf.as_str()),
                "{tool:?} lost {leaf}: {}",
                lines.out
            );
        }
    }
}

#[test]
fn a_batch_prints_each_row_under_its_heading_in_its_line_format() {
    let two = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a.rs",
                                "matches": [{"line": 3, "value": "fn a()"}]
                            }
                        ],
                        "next": {
                            "nextPage": {
                                "tool": "localSearch",
                                "input": {"cursor": "cursor-row"}
                            }
                        }
                    }
                },
                {
                    "index": 1,
                    "status": "error",
                    "data": {"errorCode": "notFound", "error": "No such path"}
                }
            ],
            "next": {
                "tool": "localSearch",
                "input": {"cursor": "cursor-envelope"}
            }
        }"#,
    );
    let asked = json_fixture(
        r#"{
            "queries": [
                {"path": ".", "matchString": ["a"]},
                {"path": "nope", "matchString": ["a"]}
            ]
        }"#,
    );
    let lines = render(ToolId::LocalSearch, &two, &asked, None).expect("text");
    assert_eq!(
        lines.out,
        [
            "## results[0]",
            "a.rs:3:fn a()",
            "# results[0] next.nextPage: octocode-mcp localSearch '{\"cursor\":\"cursor-row\"}'",
            "## results[1]",
            "errorCode: notFound",
            "error: No such path",
            "# results[1] status: error",
            "# next: octocode-mcp localSearch '{\"cursor\":\"cursor-envelope\"}'",
        ]
        .join("\n")
    );
    assert_eq!(lines.notes, "");
    // A continuation's rows are named by their queries' places.
    let resumed = json_fixture(
        r#"{
            "results": [
                {
                    "index": 2,
                    "data": {"files": [{"dir": "b", "files": ["c"]}]}
                },
                {"index": 4, "data": {"files": []}}
            ]
        }"#,
    );
    let lines = render(
        ToolId::StructureSearch,
        &resumed,
        &json_fixture(r#"{"cursor": "c"}"#),
        None,
    )
    .expect("text");
    assert!(
        lines.out.starts_with("## results[2]\n") && lines.out.contains("\n## results[4]\n"),
        "{}",
        lines.out
    );
}

/// A list of flat rows with at most one free-text field is a table: the
/// columns named once, identity first and the free text last, a field no
/// row lacks with one word on every row stated once, `-` where a row lacks
/// a field in the middle; a row ends at its last present cell.
/// Every row of the list uses the one layout.
#[test]
fn flat_rows_print_as_one_table() {
    let fetched = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "commits": [
                            {
                                "sha": "abc",
                                "date": "2026-01-01",
                                "author": "ada",
                                "state": "open"
                            },
                            {
                                "sha": "def",
                                "messageHeadline": "fix: two words",
                                "date": "2026-01-02",
                                "state": "open"
                            },
                            {
                                "sha": "fed",
                                "date": "2026-01-03",
                                "author": "bob",
                                "state": "open"
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LocalFetch, &fetched, &json!({}), None).expect("text");
    assert_eq!(
        lines.out,
        [
            "commits[]: sha date author messageHeadline  [state open]",
            "  abc 2026-01-01 ada",
            "  def 2026-01-02 - fix: two words",
            "  fed 2026-01-03 bob",
        ]
        .join("\n")
    );
    // Rows of single words alone are a table too; one row states nothing
    // once.
    let words = json_fixture(
        r#"{
            "results": [
                {"index": 0, "data": {"rows": [{"id": "a.rs", "fanIn": 2}]}}
            ]
        }"#,
    );
    let lines = render(ToolId::LocalFetch, &words, &json!({}), None).expect("text");
    assert_eq!(lines.out, "rows[]: id fanIn\n  a.rs 2");
}

/// Two free-text fields (a list with free text is one), a nested value (a
/// list of objects), a multi-line value or a value that reads as the absent
/// mark keep the `key: value` layout, for every row.
#[test]
fn rows_a_table_cannot_hold_keep_their_fields() {
    for row in [
        json_fixture(
            r#"{
                "number": 1,
                "title": "two words",
                "author": "Ada Lovelace"
            }"#,
        ),
        json_fixture(r#"{"number": 1, "labels": [{"name": "bug"}]}"#),
        json_fixture(
            r#"{
                "number": 1,
                "title": "two words",
                "labels": ["needs triage"]
            }"#,
        ),
        json_fixture(r#"{"number": 1, "body": "line\nnext"}"#),
        json_fixture(r#"{"number": 1, "state": "-"}"#),
    ] {
        let fetched =
            json!({"results":[{"index":0,"data":{"items":[{"number":2,"state":"open"},row]}}]});
        let out = render(ToolId::LocalFetch, &fetched, &json!({}), None)
            .expect("text")
            .out;
        assert!(out.starts_with("items:\n  - "), "{out}");
        assert!(!out.contains("[]:"), "{out}");
    }
}

/// A page reads as its place, `unit first-last of total`: a stated total is
/// exact, and no scope word qualifies it.
#[test]
fn a_page_count_prints_under_the_json_names() {
    let fetched = json!({"results":[{"index":0,"data":{"pagination":
        {"unit": "lines", "offset": 0, "length": 2, "total": 2}}}]});
    let exact = render(ToolId::LocalFetch, &fetched, &json!({}), None)
        .expect("text")
        .out;
    assert!(
        exact.contains("lines 1-2 of 2") && !exact.contains("AtLeast"),
        "{exact}"
    );
    assert!(
        !exact.contains("countScope") && !exact.contains("hasMore"),
        "{exact}"
    );
}

/// N4: a search answer replayed from the provider cache states when it was
/// observed once, as a trailer line that says it was cached, never as a
/// field printed after the last row; a fresh answer carries no such line.
#[test]
fn a_replayed_answer_states_when_it_was_observed_in_the_trailer() {
    let rows = json_fixture(
        r#"[
            {"fullName": "vitejs/vite", "stars": 1},
            {"fullName": "vitejs/vite-plugin-react", "stars": 2}
        ]"#,
    );
    let asked = json_fixture(r#"{"queries": [{"operation": "search", "keywords": ["vite"]}]}"#);
    let replayed = json!({"results":[{"index":0,"data":{
        "repositories": rows,
        "observedAt":"2026-11-12T06:00:00Z",
        "pagination":{"unit":"items","offset":0,"length":2,"total":9}}}]});
    let out = render(ToolId::GhSearchRepo, &replayed, &asked, None)
        .expect("text")
        .out;
    assert!(
        out.contains("# observedAt 2026-11-12T06:00:00Z (cached)"),
        "{out}"
    );
    assert!(!out.contains("\nobservedAt:"), "{out}");
    let body_end = out.find("\n#").expect("a trailer");
    assert!(!out[..body_end].contains("observedAt"), "{out}");
    let fresh = json!({"results":[{"index":0,"data":{"repositories": rows}}]});
    let out = render(ToolId::GhSearchRepo, &fresh, &asked, None)
        .expect("text")
        .out;
    assert!(!out.contains("observedAt"), "{out}");
}

/// A multi-line value that ends its last line prints no line of its own
/// after it: no indent-only line closes a read with gaps.
#[test]
fn a_value_ending_in_a_line_break_prints_no_trailing_blank_line() {
    let fetched = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "content": "1\ta1\n2\ta2\n--\n5\ta5\n6\ta6\n",
                        "totalLines": 7
                    }
                }
            ]
        }"#,
    );
    let rows = |template: &str| octocode_runtime_base::response::numbered::fixture_rows(template);
    let mut fetched = fetched;
    fetched["results"][0]["data"]["content"] = rows("1\ta1\n2\ta2\n--\n5\ta5\n6\ta6\n").into();
    let lines = render(ToolId::LocalFetch, &fetched, &json!({}), None).expect("lines");
    assert!(
        !lines
            .out
            .lines()
            .any(|line| !line.is_empty() && line.trim().is_empty()),
        "{:?}",
        lines.out
    );
    assert!(lines.out.contains(&rows("6\ta6")), "{}", lines.out);
}

#[test]
fn mixed_commit_lines_and_merge_commit_objects_print_one_line_per_commit() {
    let history = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "commits": [
                            "9339ca99a43c550b5ee36e2afe524d1c90413461 2026-11-09T01:42:12Z dtolnay: Release 1.0.19",
                            {
                                "commitSha": "9c6be1b078db93d298b02c0fb35c6b3a8f2ec5e7",
                                "committedAt": "2026-11-09T01:35:02Z",
                                "messageHeadline": "Merge pull request #72 from patrick-immometrica/no-panic",
                                "author": "dtolnay",
                                "merge": true
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    let query = json_fixture(
        r#"{"queries": [{"operation": "commit", "owner": "dtolnay", "repo": "itoa"}]}"#,
    );
    let lines = render(ToolId::GhSearchHistory, &history, &query, None).expect("lines");
    assert_eq!(
        lines.out,
        [
            "commits:",
            "  - 9339ca99a43c550b5ee36e2afe524d1c90413461 2026-11-09T01:42:12Z dtolnay: Release 1.0.19",
            "  - 9c6be1b078db93d298b02c0fb35c6b3a8f2ec5e7 2026-11-09T01:35:02Z dtolnay: Merge pull request #72 from patrick-immometrica/no-panic  [merge true]",
        ]
        .join("\n")
    );
}
