//! `syntaxTree` rows: unsupported files, line anchors, repairs and error rows.

use super::*;
use octocode_test_support::json_fixture;

/// A syntax tree of a file with no registered grammar is a failed row
/// (`status: "error"`, a declared code, the engine's message), not a partial
/// payload that exits 0.
#[test]
fn syntax_tree_of_an_unsupported_file_is_an_error_row() {
    let root = Fixture::new();
    let file = root.0.join("data.json");
    std::fs::write(&file, "{\"a\":1}\n").expect("file");
    let out = run(&root.0, json!({"operation":"syntaxTree","path":file})).expect("row");
    assert_eq!(out["status"], "error", "{out}");
    assert_eq!(out["errorCode"], "languageUnsupported", "{out}");
    assert!(
        out["error"]
            .as_str()
            .is_some_and(|message| message.contains(".json")),
        "{out}"
    );
    assert!(out.get("isPartial").is_none(), "{out}");
}

/// A document format no grammar reads offers its outline; a file whose name
/// selects no grammar (`notes.txt`, `README`) is the caller's to correct with
/// `parser` and offers the read of its text beside it.
#[test]
fn unsupported_syntax_trees_offer_document_outlines_or_text_reads() {
    let root = Fixture::new();
    use octocode_contract_types::ReadView;
    for (name, view) in [
        ("instructions.md", ReadView::Symbols),
        ("data.json", ReadView::Symbols),
        // A text read leaves `view` out: the default minify setting's.
        (
            "notes.txt",
            octocode_tools_shared::test_support::default_read_view(),
        ),
        (
            "README",
            octocode_tools_shared::test_support::default_read_view(),
        ),
    ] {
        let file = root.write(name, "# Instructions\nRead this text.\n");
        let out = match run(&root.0, json!({"operation":"syntaxTree","path":file})) {
            Ok(out) => {
                assert_eq!(out["errorCode"], "languageUnsupported", "{out}");
                out
            }
            Err(error) => {
                assert_eq!(error.code, ErrorCode::LanguageRequired, "{name}: {error:?}");
                json!({"related": [error.calls.as_deref().expect("a read")["read"]]})
            }
        };
        let unsupported = serde_json::to_value(ErrorCode::LanguageUnsupported).expect("code");
        assert_eq!(
            out["errorCode"] == unsupported,
            octocode_runtime_base::content::DocumentFormat::of(name).is_some(),
            "{name}: {out}"
        );
        let read = &out["related"][0];
        assert_eq!(read["kind"], "related", "{out}");
        assert_eq!(read["tool"], "localFetch", "{out}");
        let query = &read["input"]["queries"][0];
        assert_eq!(query["path"], file.to_string_lossy().as_ref(), "{out}");
        assert_eq!(
            octocode_tools_shared::test_support::read_view(
                octocode_runtime_base::id::ToolId::LocalFetch,
                query
            ),
            view,
            "{out}"
        );
        octocode_runtime_base::contracts::validate_built_query("localFetch", query.clone())
            .expect("valid read");
        assert!(out.get("next").is_none(), "{out}");
    }
}

/// `line` roots the tree at the smallest node covering that line: the
/// rows start at the statement, not at the file's program node.
#[test]
fn syntax_tree_starts_at_the_node_covering_a_line() {
    let root = Fixture::new();
    let file = root.0.join("a.ts");
    std::fs::write(&file, "const a = 1;\nfunction f() {\n  return a;\n}\n").expect("file");
    let out = run(
        &root.0,
        json!({"operation":"syntaxTree","path":file,"line":3}),
    )
    .expect("row");
    let first = out["nodes"][0].as_str().expect("node row");
    assert!(first.contains("return_statement 3:"), "{out}");
    assert!(!out.to_string().contains("program"), "{out}");
}

/// A `line` past the last line is invalid input that names the line
/// count, with the whole-file tree as its repair; never a failed execution
/// that suggests broadening.
#[test]
fn syntax_tree_line_past_the_end_is_invalid_input_with_a_repair() {
    let root = Fixture::new();
    let file = root.0.join("a.ts");
    std::fs::write(&file, "const a = 1;\nfunction f() {\n  return a;\n}\n").expect("file");
    let error = run(
        &root.0,
        json!({"operation":"syntaxTree","path":file,"line":99}),
    )
    .expect_err("past the end");
    assert_eq!(error.code, ErrorCode::InvalidInput, "{error:?}");
    assert!(error.message.contains("(4 lines)"), "{error:?}");
    let repair = &error.calls.as_deref().expect("repair")["repair"];
    let row = &repair["input"]["queries"][0];
    assert_eq!(row["operation"], "syntaxTree", "{repair}");
    assert!(row.get("line").is_none(), "{repair}");
    octocode_runtime_base::contracts::validate_query("structureSearch", row.clone())
        .expect("a valid repair row");
}

/// A blank `line` roots the tree at the next item and says so once, on the
/// first page only.
#[test]
fn syntax_tree_blank_line_snaps_to_the_next_item_and_notes_it_once() {
    let root = Fixture::new();
    let file = root.0.join("a.ts");
    std::fs::write(
        &file,
        "const a = 1;\n\nfunction f() {\n  const b = a;\n  const c = b;\n  return c;\n}\n",
    )
    .expect("file");
    let first = crate::ast_search::test_rows::run_window(
        &root.0,
        json!({"operation":"syntaxTree","path":file,"line":2}),
        1,
    )
    .expect("row");
    let node = first["nodes"][0].as_str().expect("node row");
    assert!(node.contains("function_declaration 3:"), "{first}");
    assert_eq!(
        first["diagnostics"][0]["code"], "syntaxTree.options.lineBlank",
        "{first}"
    );
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(next["line"], 2, "{first}");
    let second = crate::ast_search::test_rows::run_window(&root.0, next, 1).expect("page 2");
    assert!(
        second["nodes"].as_array().is_some_and(|n| !n.is_empty()),
        "{second}"
    );
    assert!(second.get("diagnostics").is_none(), "{second}");
}

/// A failed inspection states its error once: the row carries no empty
/// page, no snapshot, no single-page block and no diagnostics that repeat
/// `error`, and no recovery text about paging.
#[test]
fn syntax_tree_error_row_states_the_error_once() {
    let root = Fixture::new();
    let file = root.0.join("data.json");
    std::fs::write(&file, "{\"a\":1}\n").expect("file");
    let out = run(&root.0, json!({"operation":"syntaxTree","path":file})).expect("row");
    let mut keys: Vec<&str> = out
        .as_object()
        .expect("row")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "error",
            "errorCode",
            "operation",
            "path",
            "related",
            "status"
        ],
        "{out}"
    );
    checks::assert_absent(&out, "next page");
}

/// A syntax tree whose parse recovered from errors is the whole recovered
/// tree: the walk finished and no limit cut it, so the row is partial for
/// `parseRecovered` and claims no terminal limit. The reason is the one
/// statement of the recovery: no diagnostic row repeats it.
#[test]
fn a_recovered_syntax_tree_is_partial_without_a_terminal_limit() {
    let root = Fixture::new();
    let file = root.write("broken.ts", "function f( {\n");
    let out = run(&root.0, json!({"operation":"syntaxTree","path":file})).expect("tree");
    assert_eq!(out["isPartial"], true, "{out}");
    assert_eq!(
        out["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{out}"
    );
    assert_eq!(out.get("terminalLimit"), None, "{out}");
    assert_eq!(out.get("diagnostics"), None, "{out}");
}

/// D1, D4: a tree's coordinates and byte ranges count the source as written,
/// a secret-shaped value included (structureSearch withholds no text of a
/// file it reads), and node rows state grammar labels and coordinates, never
/// source text. The token is fake.
#[test]
fn syntax_tree_coordinates_count_the_source_as_written() {
    let root = Fixture::new();
    let token = format!("ghp_{}", "a".repeat(36));
    let function = "function after() { return 7; }";
    let source = format!("const value = \"{token}\"; {function}\n");
    let file = root.write("coordinates.ts", &source);
    let plain = run(&root.0, json!({"operation":"syntaxTree","path":file})).expect("plain tree");
    assert!(
        !plain.to_string().contains(&token),
        "node rows carry no source text: {plain}"
    );
    let out = run(
        &root.0,
        json!({"operation":"syntaxTree","path":file,"includeProvenance":true}),
    )
    .expect("tree");
    let node = out["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|row| {
            row["node"]
                .as_str()
                .is_some_and(|node| node.contains("function_declaration "))
        })
        .expect("function node");
    let start = source.find(function).expect("source function");
    assert_eq!(
        node["sourceRange"],
        json!({"startByte":start,"endByte":start+function.len()})
    );
    assert_eq!(
        out["nodes"][0]["sourceRange"],
        json!({"startByte":0,"endByte":source.len()})
    );
    // The node's columns are the source's too.
    let column = start + 1;
    let node_text = node["node"].as_str().expect("node row");
    assert!(node_text.contains(&format!("1:{column}-")), "{node_text}");
    assert_eq!(out["isPartial"], false);
}

#[test]
fn syntax_tree_snapshot_detects_an_edit_inside_a_value() {
    let root = Fixture::new();
    let source = |letter: &str| {
        format!(
            "const value = \"ghp_{}\"; function after() {{ return 7; }}\n",
            letter.repeat(36)
        )
    };
    let file = root.write("snapshot.ts", source("a"));
    let first = crate::ast_search::test_rows::run_window(
        &root.0,
        json!({"operation":"syntaxTree","path":file}),
        1,
    )
    .expect("first page");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert!(next.is_object(), "{first}");
    std::fs::write(&file, source("b")).expect("edit synthetic token");
    let resumed = crate::ast_search::test_rows::run_window(&root.0, next, 1).expect("stale row");
    assert_eq!(resumed["errorCode"], "staleSnapshot", "{resumed}");
}

/// `syntaxTree` of a directory says what it reads (one file) and leads to
/// the listing of that directory, where the file to pass is a row; the
/// message names the path as the caller wrote it.
#[test]
fn syntax_tree_of_a_directory_says_one_file_and_lists_it() {
    let root = Fixture::new();
    root.write("src/a.ts", "const a = 1;\n");
    let paths = octocode_runtime_base::test_support::workspace_policy(&root.0);
    let error = execute_row(
        json_fixture(r#"{"operation": "syntaxTree", "path": "src"}"#),
        &paths,
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .expect_err("a directory");
    assert_eq!(error.code, ErrorCode::NotAFile);
    assert!(
        error.message.contains("one file") && error.message.contains("directory"),
        "{}",
        error.message
    );
    assert!(
        !error
            .message
            .contains(&root.0.to_string_lossy().into_owned()),
        "{}",
        error.message
    );
    let lead = &error.calls.as_ref().expect("a listing lead")["viewTree"];
    assert_eq!(lead["tool"], "structureSearch", "{lead}");
    let listing = &lead["input"]["queries"][0];
    assert_eq!(listing["path"], "src", "{lead}");
    octocode_runtime_base::contracts::validate_built_query("structureSearch", listing.clone())
        .expect("a listing that runs");
}
