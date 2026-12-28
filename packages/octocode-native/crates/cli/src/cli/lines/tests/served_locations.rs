//! lspSearch location rows as the runtime serves them: a one-line `content`
//! at the row's own `line` carries no number, and a multi-line one is
//! numbered. Both print as hit lines under their file.
use super::*;
use octocode_test_support::json_fixture;

/// A served `references` answer: one-line contents, unnumbered, and the
/// column only where two rows share a line.
fn references() -> Value {
    json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "files": [
                            {
                                "path": "src/lib.ts",
                                "matches": [
                                    {"role": "declaration", "line": 1, "value": "export function helperFn(a: number): number {"},
                                    {"role": "call", "line": 4, "column": 37, "value": "export const twice = (x: number) => helperFn(helperFn(x));"},
                                    {"role": "call", "line": 4, "column": 46, "value": "export const twice = (x: number) => helperFn(helperFn(x));"}
                                ]
                            },
                            {
                                "path": "src/use.ts",
                                "matches": [
                                    {"role": "import", "line": 1, "value": "import { helperFn } from \"./lib\";"},
                                    {"role": "call", "line": 3, "value": "  return helperFn(2);"}
                                ]
                            }
                        ],
                        "matchCount": 5,
                        "matchedFiles": 2,
                        "workspaceRoot": "packages/app"
                    }
                }
            ]
        }"#,
    )
}

fn asked() -> Value {
    json_fixture(
        r#"{
            "queries": [
                {
                    "operation": "references",
                    "path": "src/lib.ts",
                    "symbolName": "helperFn",
                    "line": 1
                }
            ]
        }"#,
    )
}

#[test]
fn served_references_print_as_hit_lines_under_each_file() {
    let lines = render(ToolId::LspSearch, &references(), &asked(), None).expect("lines");
    assert_eq!(
        lines.out,
        [
            "src/lib.ts",
            "1:export function helperFn(a: number): number {  [role declaration]",
            "4:export const twice = (x: number) => helperFn(helperFn(x));  [column 37,46 role call]",
            "",
            "src/use.ts",
            "1:import { helperFn } from \"./lib\";  [role import]",
            "3:  return helperFn(2);  [role call]",
        ]
        .join("\n")
    );
    // Every other field is still stated, beside the lines.
    for fact in ["matchCount", "matchedFiles", "workspaceRoot"] {
        assert!(
            lines.notes.contains(fact) || lines.out.contains(fact),
            "{fact}: {}\n{}",
            lines.out,
            lines.notes
        );
    }
}

/// A numbered body and an unnumbered one-line row in one answer: the body's
/// lines keep their numbers and the one-line row prints at its own line.
#[test]
fn an_unnumbered_row_beside_a_numbered_body_prints_at_its_line() {
    let definition = published(json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "matches": [
                            {"path": "w.rs", "line": 73, "value": "72\t/// doc\n73\tpub fn f(\n74\t) {}"},
                            {"path": "w.rs", "line": 90, "value": "f();"}
                        ]
                    }
                }
            ]
        }"#,
    ));
    let lines = render(ToolId::LspSearch, &definition, &json!({}), None).expect("lines");
    assert_eq!(
        lines.out,
        "w.rs\n72-/// doc\n73:pub fn f(\n74-) {}\n--\n90:f();"
    );
}

/// Every declaration a served location answer lists prints in the text: a
/// hit that names its enclosing declaration by index (`in N`) states that
/// declaration, a hit opening one on its own line declares it, and no row
/// prints an index the text never resolves. One served page per operation
/// that lists declarations (`references`, `definition`, `implementation`).
#[test]
fn every_declaration_a_location_answer_lists_prints_and_no_index_dangles() {
    let page = |operation: &str, files: Value| {
        let query = json!({"queries": [{"operation": operation, "path": "src/cpu.rs", "symbolName": "host_cores"}]});
        (
            json!({"results": [{"index": 0, "data": {"files": files, "workspaceRoot": "."}}]}),
            query,
        )
    };
    let pages = [
        page(
            "references",
            json!([
                {"path": "src/cpu.rs",
                 "declarations": ["72-79:function host_cores", "87:constant HOST", "127-143:function cpu_pool"],
                 "matches": ["72:pub fn host_cores() -> usize { (role declaration)",
                             "87:    static HOST: LazyLock<B> = LazyLock::new(|| B::new(host_cores())); (in 1, role call)",
                             "136:    let desired = host_cores(); (in 2, role call)"]},
                {"path": "src/cpu/tests.rs",
                 "declarations": ["29-142:function twenty_calls"],
                 "matches": ["33:    let cores = host_cores(); (in 0, role call)",
                             "40:    assert!(host_cores() > 0); (in 0, role call)"]}
            ]),
        ),
        page(
            "definition",
            json!([
                {"path": "src/cpu.rs", "declarations": ["72-79:function host_cores"],
                 "matches": ["71-#[must_use]\n72:pub fn host_cores() -> usize {\n73-    1\n74-}"]}
            ]),
        ),
        page(
            "implementation",
            json!([
                {"path": "src/a.rs", "declarations": ["195-199:impl Spool"],
                 "matches": ["195:impl Drop for Spool {\n196-    fn drop(&mut self) {}\n197-}"]},
                {"path": "src/b.rs", "declarations": ["231-237:impl RuntimeLease"],
                 "matches": ["231:impl Drop for RuntimeLease {\n232-    fn drop(&mut self) {}\n233-}"]}
            ]),
        ),
    ];
    for (result, query) in pages {
        let out = render(ToolId::LspSearch, &result, &query, None)
            .expect("lines")
            .out;
        let operation = &query["queries"][0]["operation"];
        for file in result["results"][0]["data"]["files"]
            .as_array()
            .expect("files")
        {
            for declaration in file["declarations"].as_array().expect("declarations") {
                let declaration = declaration.as_str().expect("outline string");
                assert!(
                    out.contains(declaration),
                    "{operation}: {declaration} missing from\n{out}"
                );
            }
        }
        assert!(
            !out.contains("enclosing "),
            "{operation}: an index the text never resolves\n{out}"
        );
    }
}

/// What a location answer states once for a file (`worktree`, its matches'
/// `source`) prints on that file's heading, also for a file of one hit and
/// for symbol rows.
#[test]
fn a_location_answer_prints_what_it_states_of_each_file() {
    let file = |path: &str, matches: Value| json!({"path": path, "matches": matches, "worktree": "modified", "source": "textFallback"});
    for (operation, files, want) in [
        (
            "references",
            json!([
                file("src/a.rs", json!(["3:one();"])),
                file("src/b.rs", json!(["4:one();", "5:one();"])),
                {"path": "src/c.rs", "matches": ["6:one();"]},
            ]),
            vec![
                "src/a.rs  [worktree modified source textFallback]\n3:one();",
                "src/b.rs  [worktree modified source textFallback]\n4:one();\n5:one();",
                "src/c.rs:6:one();",
            ],
        ),
        (
            "workspaceSymbol",
            json!([file("src/a.rs", json!(["3-9:function one"]))]),
            vec!["src/a.rs  [worktree modified source textFallback]\n3: function one"],
        ),
    ] {
        let query =
            json!({"queries": [{"operation": operation, "path": "src/a.rs", "symbolName": "one"}]});
        let result = json!({"results": [{"index": 0, "data": {"files": files}}]});
        let out = render(ToolId::LspSearch, &result, &query, None)
            .expect("lines")
            .out;
        for block in want {
            assert!(
                out.contains(block),
                "{operation}: {block} missing from\n{out}"
            );
        }
    }
}
