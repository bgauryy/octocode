//! Hit lines: rg-style rows, numbering, clipping and grouped locations.
use super::*;
use octocode_test_support::json_fixture;

#[test]
fn matched_lines_decode_the_entire_array_or_leave_it_intact() {
    for input in [
        json!([]),
        json!([1, 1, u64::MAX]),
        json!([1, "2", 3]),
        json!([1, -1]),
        json!([1.5]),
        json!(null),
    ] {
        assert_eq!(
            matched_lines(&input),
            serde_json::from_value::<Vec<u64>>(input).ok()
        );
    }
}

#[test]
fn matching_key_paths_print_beside_their_hit_line() {
    let result = json!({"results":[{"index":0,"data":{"files":[{
        "path":"package.json","matchKeys":[{"line":9,"keyPath":"dependencies.core"}],
        "matches":[{"line":9,"value":"core"}]
    }]}}]});
    let query = json!({"queries":[{"path":"package.json","matchString":["core"]}]});
    let answer = render(ToolId::LocalSearch, &result, &query, None).expect("rendered hits");
    assert_eq!(
        answer.out,
        "package.json:9:core  [keyPath dependencies.core]"
    );
}

#[test]
fn hits_print_like_rg_and_lose_no_field() {
    let lines = render(ToolId::LocalSearch, &sample(), &context(), None).expect("lines");
    assert_eq!(
        lines.out,
        [
            "a.rs",
            "25-use a;",
            "26:use SearcherBuilder;",
            "27-use b;",
            "--",
            "996-) {",
            "997:  let sb = SearcherBuilder::new();  [function build 992-1016]",
            "# rowPart: part 1 of 2",
            "# warnings: incomplete",
            "# next: octocode-mcp localSearch '{\"cursor\":\"issued-response-page\"}'",
            "# next.nextPage: octocode-mcp localSearch '{\"cursor\":\"issued-tool-page\"}'",
        ]
        .join("\n")
    );
    assert_eq!(
        lines.notes,
        "# matchCount 2 matchedLineCount 2\n# root: /nowhere (paths are relative to it)"
    );
    for evidence in [
        "use a;",
        "use SearcherBuilder;",
        "use b;",
        "let sb = SearcherBuilder::new();",
    ] {
        assert!(lines.out.contains(evidence));
    }
}

#[test]
fn numbering_follows_the_query_and_matched_lines() {
    // Without context, a `N:` prefix is the line's own text.
    let tsv = published(json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [{"path": "t", "matches": [{"line": 3, "value": "3\tfoo"}]}]
                    }
                }
            ]
        }"#,
    ));
    assert_eq!(
        render(ToolId::LocalSearch, &tsv, &json!({}), None)
            .expect("lines")
            .out,
        format!("t:3:{}", fixture_rows("3\tfoo"))
    );
    // With context, `matchedLines` marks every hit.
    let merged = published(json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a",
                                "matches": [
                                    {
                                        "line": 2,
                                        "matchedLines": [2, 3],
                                        "value": "1-\tx\n2\tfoo\n3\tfoo"
                                    }
                                ]
                            }
                        ]
                    }
                }
            ]
        }"#,
    ));
    assert_eq!(
        render(ToolId::LocalSearch, &merged, &context(), None)
            .expect("lines")
            .out,
        "a\n1-x\n2:foo\n3:foo"
    );
    // A clipped snippet that is not numbered prints in the generic layout.
    let clipped = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a",
                                "matches": [{"line": 6, "value": "xxx…", "clipped": true}]
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LocalSearch, &clipped, &context(), None).expect("text");
    assert_eq!(
        lines.out,
        "files:\n  - path: a\n    matches[]: line value clipped\n      6 xxx… true"
    );
}

#[test]
fn empty_values_crlf_and_clipped_structural_matches() {
    let blank = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a",
                                "matches": [{"line": 4, "value": ""}, {"line": 5, "value": "x\r"}]
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    assert_eq!(
        render(ToolId::LocalSearch, &blank, &json!({}), None)
            .expect("lines")
            .out,
        "a\n4:\n5:x\r"
    );
    let ast = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "m.ts",
                                "matches": [
                                    {
                                        "line": 1,
                                        "endLine": 3,
                                        "column": 1,
                                        "value": "function foo(a) …",
                                        "clipped": true
                                    }
                                ]
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    assert_eq!(
        render(
            ToolId::StructureSearch,
            &ast,
            &json!({"queries": [{"operation": "match"}]}),
            None
        )
        .expect("lines")
        .out,
        "m.ts:1:function foo(a) …  [endLine 3 column 1 clipped true]"
    );
}

/// Several hits name their file once, and a declaration only when it changes:
/// a long path on every line made the text larger than the JSON.
#[test]
fn several_hits_print_their_file_and_each_declaration_once() {
    let result = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a.rs",
                                "declarations": [
                                    {
                                        "symbolName": "first",
                                        "kind": "function",
                                        "line": 1,
                                        "endLine": 4
                                    },
                                    {
                                        "symbolName": "second",
                                        "kind": "function",
                                        "line": 5,
                                        "endLine": 7
                                    }
                                ],
                                "matches": [
                                    {"line": 2, "value": "needle();", "enclosing": 0},
                                    {"line": 3, "value": "needle();", "enclosing": 0},
                                    {"line": 6, "value": "needle();", "enclosing": 1}
                                ]
                            },
                            {
                                "path": "b.rs",
                                "matches": [{"line": 9, "value": "needle();"}]
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LocalSearch, &result, &json!({}), None).expect("lines");
    assert_eq!(
        lines.out,
        "a.rs\n2:needle();  [function first 1-4]\n3:needle();\n6:needle();  [function second 5-7]\nb.rs:9:needle();"
    );
}

/// A merged window holds hits of two declarations: its `enclosing` is one
/// index per `matchedLines` entry, and each hit line states its own
/// declaration. A window inside one declaration, with one index, states it once.
#[test]
fn a_merged_window_states_the_declaration_of_each_hit_it_holds() {
    let result = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "a.rs",
                                "declarations": [
                                    {"symbolName": "first", "kind": "function", "line": 1, "endLine": 4},
                                    {"symbolName": "second", "kind": "function", "line": 5, "endLine": 7}
                                ],
                                "matches": [
                                    {
                                        "line": 3,
                                        "endLine": 6,
                                        "value": "needle();\n}\nfn second() {\nneedle();",
                                        "matchedLines": [3, 6],
                                        "enclosing": [0, 1]
                                    }
                                ]
                            },
                            {
                                "path": "b.rs",
                                "declarations": [
                                    {"symbolName": "only", "kind": "function", "line": 1, "endLine": 9}
                                ],
                                "matches": [
                                    {"line": 2, "endLine": 3, "value": "needle();\nneedle();", "matchedLines": [2, 3], "enclosing": 0}
                                ]
                            }
                        ]
                    }
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LocalSearch, &result, &json!({}), None).expect("lines");
    assert_eq!(
        lines.out,
        "a.rs\n3:needle();  [function first 1-4]\n4:}\n5:fn second() {\n6:needle();  [function second 5-7]\n\nb.rs\n2:needle();  [function only 1-9]\n3:needle();"
    );
}

#[test]
fn a_single_multiline_hit_prints_its_file_once_and_keeps_every_line() {
    let path = "src/é/long/path/multiline.rs";
    let result = json!({"results":[{"index":0,"data":{"files":[{
        "path":path,
        "matches":[{"line":2,"endLine":4,"column":3,
            "value":"fn café() {\n    call();\r\n}"}]
    }]}}]});
    // A structureSearch row is a match row by the operation its query names.
    for (tool, asked) in [
        (ToolId::LocalSearch, json!({})),
        (
            ToolId::StructureSearch,
            json!({"queries": [{"operation": "match"}]}),
        ),
    ] {
        let lines = render(tool, &result, &asked, None).expect("lines");
        assert_eq!(
            lines.out,
            format!("{path}\n2:fn café() {{  [column 3]\n3:    call();\r\n4:}}")
        );
    }
}

/// A location answer groups its rows by file; each still prints as a hit.
#[test]
fn grouped_location_rows_print_as_hits() {
    let result = published(json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "operation": "references",
                        "files": [
                            {
                                "path": "a.rs",
                                "matches": [
                                    {"line": 2, "value": "2\tneedle();\n", "role": "call"},
                                    {"line": 6, "value": "6\tneedle();\n", "role": "call"}
                                ]
                            }
                        ]
                    }
                }
            ]
        }"#,
    ));
    let lines = render(ToolId::LspSearch, &result, &json!({}), None).expect("lines");
    assert!(lines.out.starts_with("a.rs\n2:needle();"), "{}", lines.out);
    assert!(lines.out.contains("\n6:needle();"), "{}", lines.out);
}

/// A text field every hit of a file holds states once per run of equal
/// values; a column the line spells the symbol at, and nowhere else, is left
/// to the text; hits on one line print it once with each column.
#[test]
fn location_labels_state_once_per_run_and_columns_only_where_needed() {
    let hit = |line: u64, text: &str, column: u64, role: &str| {
        json!({"line":line,"column":column,
            "value":fixture_rows(&format!("{line}\t{text}\n")),"role":role})
    };
    let result = json!({"results":[{"index":0,"data":{"operation":"references","files":[{
        "path":"a.ts",
        "matches":[
            hit(1, "import { needle } from './b';", 10, "import"),
            hit(4, "needle(needle);", 1, "call"),
            hit(4, "needle(needle);", 8, "call"),
            hit(6, "  needle();", 3, "call"),
            hit(8, "  /* needle */ needle();", 16, "call"),
            hit(9, "export { needle };", 10, "reference")
        ]
    }]}}]});
    let asked = json_fixture(
        r#"{
            "queries": [
                {
                    "operation": "references",
                    "path": "b.ts",
                    "symbolName": "needle",
                    "line": 1
                }
            ]
        }"#,
    );
    let lines = render(ToolId::LspSearch, &result, &asked, None).expect("lines");
    assert_eq!(
        lines.out,
        [
            "a.ts",
            "1:import { needle } from './b';  [role import]",
            "4:needle(needle);  [column 1,8 role call]",
            "6:  needle();",
            "8:  /* needle */ needle();  [column 16]",
            "9:export { needle };  [role reference]",
        ]
        .join("\n")
    );
    // A field only some hits hold prints on each of them.
    let mut sourced = result.clone();
    sourced["results"][0]["data"]["files"][0]["matches"][0]["source"] = "recovered".into();
    sourced["results"][0]["data"]["files"][0]["matches"][3]["source"] = "recovered".into();
    let out = render(ToolId::LspSearch, &sourced, &asked, None)
        .expect("lines")
        .out;
    assert!(out.contains("[role import source recovered]"), "{out}");
    assert!(out.contains("6:  needle();  [source recovered]"), "{out}");
    // Without the symbol's name nothing says where it is: every column stays.
    let lines = render(ToolId::LspSearch, &result, &json!({}), None).expect("lines");
    assert!(
        lines.out.contains("6:  needle();  [column 3]"),
        "{}",
        lines.out
    );
}

#[test]
fn alias_token_columns_survive_text_rendering_and_lone_hits_use_utf16() {
    let result = json!({"results":[{"data":{"files":[{"path":"a.ts","matches":[
        {"line":1,"column":3,"value":"  greet as hello,","role":"import","importRole":"importedName"},
        {"line":1,"column":12,"value":"  greet as hello,","role":"import","importRole":"localAlias"},
        {"line":2,"column":7,"value":"\"🙂\"; greet();","role":"call"}
    ]}]}}]});
    let query =
        json!({"queries":[{"operation":"references","path":"b.ts","symbolName":"greet","line":1}]});
    let out = render(ToolId::LspSearch, &result, &query, None)
        .expect("lines")
        .out;
    assert!(out.contains("column 3 "), "{out}");
    assert!(out.contains("column 12 "), "{out}");
    assert!(!out.contains("column 7"), "{out}");
}

/// A request shape the runtime repairs before the call runs (a scalar where
/// a list is declared, a bare row) prints exactly as its contract form
/// does: one file line number on each line (`N:` a hit, `N-` context),
/// never the value's own `N:` prefix printed after the hit's line.
#[test]
fn a_repaired_request_shape_prints_as_its_contract_form() {
    let object = render(ToolId::LocalSearch, &sample(), &context(), None)
        .expect("lines")
        .out;
    for repaired in [
        json_fixture(
            r#"{
                "queries": [{"path": "s", "matchString": "x", "contextLines": {"before": 1, "after": 1}}]
            }"#,
        ),
        json_fixture(
            r#"{"path": "s", "matchString": ["x"], "contextLines": {"before": 1, "after": 1}}"#,
        ),
    ] {
        let lines = render(ToolId::LocalSearch, &sample(), &repaired, None).expect("lines");
        assert_eq!(lines.out, object, "{repaired}");
    }
    assert!(object.contains("\n26:use SearcherBuilder;"), "{object}");
    for line in object
        .lines()
        .filter(|line| line.starts_with(char::is_numeric))
    {
        let text = line.trim_start_matches(char::is_numeric);
        let text = text
            .strip_prefix(':')
            .or_else(|| text.strip_prefix('-'))
            .expect("N: or N- before the text");
        // The text reads as no further numbered row.
        assert!(
            octocode_runtime_base::response::numbered::numbered_row(text).is_none(),
            "a second line number: {line}"
        );
    }
}

/// Counts by file print as one table whatever count field the files share
/// (`countMatches` gives `matchCount`, `countLines` `matchedLineCount`): the
/// head names the field once, each file is `N path`, and no file restates
/// the field in `[ … ]`.
#[test]
fn count_views_print_one_table_whatever_their_count() {
    for (view, field) in [
        ("countMatches", "matchCount"),
        ("countLines", "matchedLineCount"),
    ] {
        let mut files = Vec::new();
        for (path, count) in [("hits.txt", 60), ("longline.txt", 1)] {
            let mut file = json!({ "path": path });
            file[field] = count.into();
            files.push(file);
        }
        let mut data = json!({"matchedFiles": 2, "filesScanned": 4, "files": files});
        data[field] = 61.into();
        let result = json!({"results": [{"index": 0, "data": data}]});
        let asked = json!({"queries": [{"path": "data", "matchString": ["beacon"], "view": view}]});
        let out = render(ToolId::LocalSearch, &result, &asked, None)
            .expect("text")
            .out;
        let heads: Vec<&str> = out.lines().filter(|line| line.contains("[]:")).collect();
        assert_eq!(heads, [format!("files[]: {field} path")], "{view}:\n{out}");
        for (count, path) in [(60, "hits.txt"), (1, "longline.txt")] {
            assert!(
                out.lines()
                    .any(|line| line.trim() == format!("{count} {path}")),
                "{view} {path}:\n{out}"
            );
        }
        assert!(!out.contains(&format!("[{field}")), "{view}:\n{out}");
    }
}

/// Each row of a batch names its files' counts as its own query's view
/// counts them (`-c` lines, `--count-matches` matches), the field its own
/// total states, whichever query comes first.
#[test]
fn each_row_names_its_file_counts_by_its_own_view() {
    let row = |index: u64, total: &str| {
        let mut data = json!({"filesScanned": 2, "matchedFiles": 2,
            "files": [{"src/": ["a.rs (2)", "b.rs (3)"]}]});
        data[total] = 5.into();
        json!({"index": index, "data": data})
    };
    let views = [
        ("-c", "matchedLineCount"),
        ("--count-matches", "matchCount"),
    ];
    for order in [[0, 1], [1, 0]] {
        let asked: Vec<Value> = order
            .iter()
            .map(|at| json!({"rgCommand": format!("rg {} fn src", views[*at].0)}))
            .collect();
        let rows: Vec<Value> = order
            .iter()
            .zip(0..)
            .map(|(at, index)| row(index, views[*at].1))
            .collect();
        let out = render(
            ToolId::LocalSearch,
            &json!({"results": rows}),
            &json!({"queries": asked}),
            None,
        )
        .expect("text")
        .out;
        for (at, index) in order.iter().zip(0..) {
            let section = out
                .split(&format!("## results[{index}]"))
                .nth(1)
                .and_then(|rest| rest.split("## results[").next())
                .unwrap_or_else(|| panic!("results[{index}]:\n{out}"));
            let heads: Vec<&str> = section
                .lines()
                .filter(|line| line.contains("[]:"))
                .map(str::trim)
                .collect();
            let field = views[*at].1;
            assert_eq!(heads, [format!("files[]: {field} name")], "{index}:\n{out}");
        }
    }
}

/// A `-c` that rg counts as matches (under `-U`, a pattern that can match a
/// line break) names its file counts `matchCount`, as the tool runs it, on
/// any page, a later one that no longer states the totals included; a `-c`
/// whose pattern cannot match a line break, `-U` or not, counts lines.
#[test]
fn a_multiline_count_names_its_file_counts_as_the_tool_runs_it() {
    for (command, field) in [
        (r"rg -U -c 'pub\s' src", "matchCount"),
        (r"rg -U -c 'b\nc' src", "matchCount"),
        ("rg -U -c pub src", "matchedLineCount"),
        (r"rg -c 'pub\s' src", "matchedLineCount"),
    ] {
        let page = json!({"results": [{"index": 0, "data": {
            "files": [{"src/": ["a.rs (2)", "b.rs (3)"]}]}}]});
        let out = render(
            ToolId::LocalSearch,
            &page,
            &json!({"queries": [{"rgCommand": command}]}),
            None,
        )
        .expect("text")
        .out;
        let heads: Vec<&str> = out
            .lines()
            .filter(|line| line.contains("[]:"))
            .map(str::trim)
            .collect();
        assert_eq!(
            heads,
            [format!("files[]: {field} name")],
            "{command}:\n{out}"
        );
    }
}

/// TC7: ghSearchCode states each hit as one numbered line (`"N:text"`);
/// the text view prints it as the `{line, value}` hit it stands for.
#[test]
fn a_line_first_hit_prints_as_the_hit_it_stands_for() {
    let row = |matches: Value| {
        json!({"results": [{"index": 0, "data": {
            "files": [{"path": "src/a.js", "matches": matches}], "commitSha": "abc"}}]})
    };
    let query = json!({"queries": [{"owner": "o", "repo": "r", "keywords": ["fn"]}]});
    let objects = render(
        ToolId::GhSearchCode,
        &row(json!([{"line": 3, "value": "fn a()"}, {"line": 9, "value": "fn b(x)\tok"}])),
        &query,
        None,
    )
    .expect("lines");
    let strings = render(
        ToolId::GhSearchCode,
        &row(published(json!(["3\tfn a()", "9\tfn b(x)\tok"]))),
        &query,
        None,
    )
    .expect("lines");
    assert_eq!(strings.out, objects.out);
    assert_eq!(strings.notes, objects.notes);
    assert_eq!(
        strings.out,
        "src/a.js\n3:fn a()\n9:fn b(x)\tok\n# commitSha: abc"
    );
}

#[test]
fn gh_search_code_prints_rg_lines_with_declarations_context_and_unresolved_files() {
    let query = json!({"queries": [{"owner": "dtolnay", "repo": "itoa", "keywords": ["Buffer"]}]});
    // The listed lines' marks state which are hits (`N:`) and which their
    // context (`N-`): the text prints them as rg does.
    let output = published(json!({
        "results": [{
            "index": 0,
            "data": {
                "files": [
                    {
                        "path": "README.md",
                        "declarations": ["26-37\tsection Example"],
                        "matches": ["30\t    let mut buffer = itoa::Buffer::new();"]
                    },
                    {
                        "path": "src/lib.rs",
                        "declarations": [
                            "72-74\tstruct Buffer",
                            "93-114\timpl Buffer"
                        ],
                        "matches": [
                            "21-\t//! ```",
                            "22\t//! let mut buffer = itoa::Buffer::new();",
                            "23-\t//! let printed = buffer.format(128u64);",
                            "72\tpub struct Buffer {",
                            "98\t    pub fn new() -> Buffer {"
                        ]
                    },
                    {
                        "path": "vendor/huge.min.js",
                        "lineResolved": false
                    }
                ],
                "commitSha": "9339ca99a43c550b5ee36e2afe524d1c90413461"
            }
        }]
    }));
    let lines = render(ToolId::GhSearchCode, &output, &query, None).expect("lines");
    assert_eq!(
        lines.out,
        [
            format!(
                "README.md:30:    let mut buffer = itoa::Buffer::new();  [{}]",
                fixture_rows("26-37\tsection Example")
            ),
            String::new(),
            "src/lib.rs".into(),
            "21-//! ```".into(),
            "22://! let mut buffer = itoa::Buffer::new();".into(),
            "23-//! let printed = buffer.format(128u64);".into(),
            "--".into(),
            format!(
                "72:pub struct Buffer {{  [declares {}]",
                fixture_rows("72-74\tstruct Buffer")
            ),
            "--".into(),
            format!(
                "98:    pub fn new() -> Buffer {{  [{}]",
                fixture_rows("93-114\timpl Buffer")
            ),
            "vendor/huge.min.js  [lineResolved false]".into(),
            "# commitSha: 9339ca99a43c550b5ee36e2afe524d1c90413461".into(),
        ]
        .join("\n")
    );
    // A `matchedLines` the row states (a pick) prints alike.
    let mut stated = output.clone();
    stated["results"][0]["data"]["files"][1]["matchedLines"] = json!([22, 72, 98]);
    assert_eq!(
        render(ToolId::GhSearchCode, &stated, &query, None)
            .expect("lines")
            .out,
        lines.out
    );
}

#[test]
fn gh_search_code_read_hits_channel_prints_as_next_reference() {
    let query =
        json!({"queries": [{"owner": "vitejs", "repo": "vite", "keywords": ["createServer"]}]});
    let output = published(json!({
        "results": [{
            "index": 0,
            "data": {
                "files": [
                    {
                        "path": "src/a.ts",
                        "matches": ["10\texport function createServer() {"],
                        "matchedLines": [20, 30],
                        "readHits": "readHits"
                    },
                    {
                        "path": "src/b.ts",
                        "matches": ["5\tcreateServer()"],
                        "matchedLines": [15],
                        "readHits": "readHits2"
                    }
                ],
                "commitSha": "9339ca99a43c550b5ee36e2afe524d1c90413461"
            }
        }]
    }));
    let lines = render(ToolId::GhSearchCode, &output, &query, None).expect("lines");
    assert!(
        lines
            .out
            .contains("a.ts  [matchedLines 20,30 next.readHits]"),
        "{}",
        lines.out
    );
    assert!(
        lines.out.contains("b.ts  [matchedLines 15 next.readHits2]"),
        "{}",
        lines.out
    );
    assert!(!lines.out.contains("readHits readHits"), "{}", lines.out);
}

/// A localSearch span equal to the command's one pattern leaves out its
/// `value` (the request states it): it prints as the same span holding the
/// pattern does, beside a span spelled otherwise that keeps its own.
/// Without one pattern to read (several `-e`), the spans print as the
/// fields they hold.
#[test]
fn a_span_without_its_value_prints_the_one_term() {
    let page = |first: serde_json::Value, last: serde_json::Value| {
        json!({"results": [{"index": 0, "data": {"files": [
            {"path": "src/lock.rs", "matches": [
                first,
                {"line": 7, "column": 2, "value": "Needle"},
                last
            ]},
            {"path": "src/other.rs", "matches": [{"line": 1, "column": 1}]}
        ]}}]})
    };
    let omitted = page(
        json!({"line": 3, "column": 9}),
        json!({"line": 12, "column": 5}),
    );
    let mut stated = page(
        json!({"line": 3, "column": 9, "value": "needle"}),
        json!({"line": 12, "column": 5, "value": "needle"}),
    );
    stated["results"][0]["data"]["files"][1]["matches"][0]["value"] = json!("needle");
    let query = |command: &str| json!({"queries": [{"rgCommand": command}]});
    let one = query("rg -o needle src");
    let printed = render(ToolId::LocalSearch, &omitted, &one, None).expect("lines");
    let expected = render(ToolId::LocalSearch, &stated, &one, None).expect("lines");
    assert_eq!(printed.out, expected.out);
    assert_eq!(printed.notes, expected.notes);
    assert!(printed.out.contains("3:needle"), "{}", printed.out);
    assert!(printed.out.contains("7:Needle"), "{}", printed.out);
    let several = query("rg -o -e needle -e pin src");
    let printed = render(ToolId::LocalSearch, &omitted, &several, None).expect("lines");
    assert!(!printed.out.contains(":needle"), "{}", printed.out);
}

/// An `structureSearch` group of the request's inline `code` names no file: its
/// hits print as `line:text` rows under no path, in every view, and no
/// field is lost.
#[test]
fn a_group_of_inline_code_prints_its_hits_without_a_path() {
    let query = json!({"queries": [{"operation": "match", "code": "foo(1); foo(3)",
        "parser": "typescript", "rule": {"pattern": "foo($A)"}}]});
    let hits = json!({"results": [{"index": 0, "data": {"matchCount": 2, "files": [
        {"matches": [{"line": 1, "value": "foo(1)"}, {"line": 1, "value": "foo(3)"}]}]}}]});
    let counted = json!({"results": [{"index": 0, "data": {"matchCount": 2, "files": [
        {"matchCount": 2}]}}]});
    let lines = render(ToolId::StructureSearch, &hits, &query, None).expect("lines");
    let rows: Vec<&str> = lines.out.lines().take(2).collect();
    assert_eq!(rows, ["1:foo(1)", "1:foo(3)"], "{}", lines.out);
    let lines = render(ToolId::StructureSearch, &counted, &query, None).expect("lines");
    assert!(lines.out.contains("matchCount 2"), "{}", lines.out);
    assert!(!lines.out.contains("files"), "the rg layout: {}", lines.out);
    // Only structureSearch groups may lack a path: another tool's row without one
    // prints in the generic layout, never under an empty name.
    let other = render(ToolId::LocalSearch, &hits, &query, None).expect("lines");
    assert!(other.out.contains("files"), "{}", other.out);
}

/// A localSearch hit list the response stage wrote as hit strings prints
/// exactly as the same hits as objects: each string reads back as its row.
#[test]
fn hit_strings_print_as_their_rows() {
    let objects = json!({"results":[{"index":0,"data":{"files":[{
        "path":"a.rs",
        "declarations":[fixture_rows("992-1016\tfunction build")],
        "matches":[
            {"line":26,"value":"use SearcherBuilder;"},
            {"line":997,"value":"  let sb = SearcherBuilder::new(); (in 9)","enclosing":0}
        ]
    }]}}]});
    let mut strings = objects.clone();
    let hits = strings["results"][0]["data"]["files"][0]["matches"]
        .as_array_mut()
        .expect("hits");
    for hit in hits.iter_mut() {
        *hit = octocode_runtime_base::response::symbol_outline::hit_text(hit)
            .map_or(hit.clone(), serde_json::Value::String);
    }
    assert!(hits.iter().all(serde_json::Value::is_string), "{strings}");
    let query = json!({"queries":[{"path":"a.rs","matchString":["SearcherBuilder"]}]});
    let as_objects = render(ToolId::LocalSearch, &objects, &query, None).expect("objects");
    let as_strings = render(ToolId::LocalSearch, &strings, &query, None).expect("strings");
    assert_eq!(as_strings.out, as_objects.out);
    assert!(
        as_strings
            .out
            .contains("997:  let sb = SearcherBuilder::new(); (in 9)"),
        "{}",
        as_strings.out
    );
}

/// Hits that name their enclosing declaration by index (`(in N)`) still
/// state the declaration a hit's own line declares, as a file with no index
/// does, and a declaration no hit claims is still printed: the line text
/// carries every declaration the structured reply carries.
#[test]
fn indexed_hits_still_state_the_declarations_their_lines_declare() {
    let result = json!({"results":[{"index":0,"data":{"files":[{
        "path":"a.rs",
        "declarations":[
            "1-4:function first",
            "5-12:impl Parsers",
            "6-8:method compile",
            "20-22:function unclaimed"
        ],
        "matches":[
            "1:fn first(",
            "6:    fn compile( (in 1)"
        ]
    }]}}]});
    let lines = render(ToolId::LocalSearch, &result, &json!({}), None).expect("lines");
    for declaration in [
        "1-4:function first",
        "5-12:impl Parsers",
        "6-8:method compile",
        "20-22:function unclaimed",
    ] {
        assert!(
            lines.out.contains(declaration),
            "{declaration} is missing from:\n{}",
            lines.out
        );
    }
}

/// A hit names the declaration it sits in (`in N`) or the one it declares,
/// never both: a hit on the line a declaration opens declares it only when
/// its `in` does not name it (a match past the name, such as a return type,
/// sits in the method it opens).
#[test]
fn a_hit_inside_the_declaration_its_line_opens_does_not_declare_it() {
    let result = json!({"results":[{"index":0,"data":{"files":[{
        "path":"cpu.rs",
        "declarations":["28:struct Computing","47-50:method enter"],
        "matches":["28:pub struct Computing<'a>(&'a CpuBudget);",
                   "47:    pub fn enter(&self) -> Computing<'_> { (in 1)"]
    }]}}]});
    let query = json!({"queries":[{"rgCommand":"rg -n Computing cpu.rs"}]});
    let out = render(ToolId::LocalSearch, &result, &query, None)
        .expect("lines")
        .out;
    assert!(
        out.contains("28:pub struct Computing<'a>(&'a CpuBudget);  [declares 28:struct Computing]"),
        "{out}"
    );
    assert!(
        out.contains("47:    pub fn enter(&self) -> Computing<'_> {  [47-50:method enter]"),
        "{out}"
    );
    assert!(!out.contains("declares 47-50"), "{out}");
}

#[test]
fn repeated_labels_resume_after_changes_and_keep_sparse_fields() {
    let result = json!({"results":[{"data":{"files":[{"path":"a.ts","matches":[
        {"line":1,"value":"first","role":"call","source":"recovered"},
        {"line":2,"value":"second","role":"call","endLine":9,"clipped":true},
        {"line":3,"value":"third","role":"reference"},
        {"line":4,"value":"fourth","role":"call","source":"recovered"}
    ]}]}}]});
    let out = render(ToolId::LspSearch, &result, &json!({}), None)
        .expect("lines")
        .out;
    assert_eq!(out.matches("role call").count(), 2, "{out}");
    assert_eq!(out.matches("source recovered").count(), 2, "{out}");
    assert!(out.contains("2:second  [endLine 9 clipped true]"), "{out}");
    assert!(out.contains("3:third  [role reference]"), "{out}");
    assert!(
        out.contains("4:fourth  [role call source recovered]"),
        "{out}"
    );
}

/// A cut ghSearchCode row (`hitLinesNotListed`): its `matches` mark each
/// listed line a hit (`N:`) or context (`N-`), and its `matchedLines` name
/// only the hits it leaves unlisted. The text prints every listed line with
/// the mark the reply gave it, still names each unlisted hit, and states an
/// enclosing declaration on a hit line, never on context. Rows as
/// pallets/click and psf/requests answered them.
#[test]
fn a_cut_gh_search_code_row_keeps_its_marks_and_its_unlisted_hits() {
    use octocode_runtime_base::response::numbered::{Mark, numbered_row};
    let query = json!({"queries": [{"owner": "psf", "repo": "requests",
        "keywords": ["timeout"], "contextLines": {"before": 3, "after": 3}}]});
    let output = published(json!({"results": [{"index": 0, "data": {
        "partialReasons": ["hitLinesNotListed"],
        "files": [
            {
                "path": "src/requests/status_codes.py",
                "matches": [
                    "60-\t    405: (\"method_not_allowed\", \"not_allowed\"),",
                    "61-\t    406: (\"not_acceptable\",),",
                    "62-\t    407: (\"proxy_authentication_required\", \"proxy_auth\"),",
                    "63\t    408: (\"request_timeout\", \"timeout\"),",
                    "64-\t    409: (\"conflict\",),",
                    "65-\t    410: (\"gone\",),",
                    "66-\t    411: (\"length_required\",),"
                ],
                "matchedLines": [97],
                "readHits": "readHits2"
            },
            {
                "path": "docs/prompts.md",
                "declarations": ["21-70\tsection Option Prompts"],
                "matches": [
                    "33-\t",
                    "34-\t    @click.command()",
                    "35\t    @click.option('--name', prompt=True)",
                    "36-\t    def hello(name):",
                    "37-\t        click.echo(f\"Hello {name}!\")"
                ],
                "matchedLines": [1, 6, 47],
                "readHits": "readHits"
            },
            {
                "path": "src/click/termui.py",
                "matches": [
                    "34\tvisible_prompt_func: t.Callable[[str], str] = input",
                    "35-\t",
                    "36-\t_ansi_colors = {"
                ],
                "matchedLines": [32, 79],
                "readHits": "readHits"
            }
        ],
        "commitSha": "76dfda3dbbe33933fa68700320ad889a3b97aa6a"
    }}]}));
    let out = render(ToolId::GhSearchCode, &output, &query, None)
        .expect("lines")
        .out;
    for file in output["results"][0]["data"]["files"]
        .as_array()
        .expect("files")
    {
        let path = file["path"].as_str().expect("path");
        let block: Vec<&str> = out
            .split("\n\n")
            .find(|block| block.starts_with(path))
            .expect("the file's block")
            .lines()
            .filter(|line| !line.starts_with("# "))
            .collect();
        // Every unlisted hit is still named.
        let unlisted: Vec<String> = file["matchedLines"]
            .as_array()
            .expect("unlisted")
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(
            block[0].contains(&format!("[matchedLines {}", unlisted.join(","))),
            "{out}"
        );
        // Each listed line carries the reply's own mark.
        let listed: Vec<_> = file["matches"]
            .as_array()
            .expect("matches")
            .iter()
            .map(|row| numbered_row(row.as_str().expect("row")).expect("numbered"))
            .collect();
        assert_eq!(block.len(), listed.len() + 1, "{out}");
        for (printed, row) in block[1..].iter().zip(&listed) {
            let sep = match row.mark {
                Mark::Selected => ':',
                Mark::Context => '-',
            };
            assert!(
                printed.starts_with(&format!("{}{sep}{}", row.line, row.text)),
                "line {} prints as {printed:?}:\n{out}",
                row.line
            );
            // A note (an enclosing declaration) sits on a hit, never context.
            if printed.len() > format!("{}{sep}{}", row.line, row.text).len() {
                assert_eq!(row.mark, Mark::Selected, "{printed:?}:\n{out}");
            }
        }
    }
    let section = fixture_rows("21-70\tsection Option Prompts");
    assert!(
        out.contains(&format!(
            "35:    @click.option('--name', prompt=True)  [{section}]"
        )),
        "{out}"
    );
}
