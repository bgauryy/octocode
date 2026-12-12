//! Symbol outlines, locations and declaration content: compact rows,
//! one-based coordinates and capped bodies.

use super::*;
use octocode_test_support::json_fixture;

#[test]
fn document_symbols_are_compact_outline_rows() {
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{
            "operation": "documentSymbols",
            "path": "file:///repo/src/lib.rs"
        }"#,
    ))
    .expect("document symbols query");
    let range = |start: u64, start_char: u64, end: u64| {
        serde_json::json!({
            "start": {"line": start, "character": start_char},
            "end": {"line": end, "character": 1}
        })
    };
    let symbol = |name: &str, kind: u64, full: (u64, u64), anchor: (u64, u64)| {
        serde_json::json!({
            "name": name,
            "kind": kind,
            "range": range(full.0, 0, full.1),
            "selectionRange": range(anchor.0, anchor.1, anchor.0)
        })
    };
    let mut greeter = symbol("Greeter", 5, (2, 8), (2, 7));
    greeter["children"] = serde_json::json!([symbol("greet", 6, (3, 5), (3, 5))]);
    // Rust `impl` blocks are `object` symbols (an `impl`, as the syntax
    // tools name it); their members are listed. rust-analyzer's label leads
    // with the kind word, which the row states once, as structureSearch does
    // (`impl Greeter`, not `impl impl Greeter`).
    let mut implementation = symbol("impl Greeter", 19, (16, 20), (16, 5));
    implementation["children"] = serde_json::json!([symbol("new", 12, (17, 19), (17, 7))]);
    // A function's locals are its body's, left out of the outline and
    // counted; `locals: true` lists them under it.
    let mut outer = symbol("outer", 12, (22, 30), (22, 3));
    outer["children"] = serde_json::json!([symbol("x", 13, (23, 23), (23, 8))]);
    let raw = serde_json::json!([
        greeter,
        // Doc comment / attribute lines are part of `range`; the row's line
        // is the name line (`selectionRange`), a usable line.
        symbol("documented", 12, (10, 14), (12, 7)),
        implementation,
        outer,
        // Two symbols on one line carry their 1-based column.
        symbol("a", 14, (32, 32), (32, 6)),
        symbol("b", 14, (32, 32), (32, 13)),
    ]);

    let envelope = items_payload(&query, "documentSymbols", raw.clone(), TEST_BUDGET);
    assert!(envelope["lsp"].get("source").is_none(), "{envelope}");
    assert!(envelope.get("summary").is_none(), "{envelope}");
    // Outline rows: members nest under their container, a multi-line
    // declaration states its range, and two symbols on one line carry
    // their 1-based column.
    assert_eq!(
        serde_json::json!({"operation": envelope["operation"], "symbols": envelope["symbols"]}),
        json_fixture(
            r#"{
                "operation": "documentSymbols",
                "symbols": [
                    {
                        "symbolName": "Greeter",
                        "kind": "class",
                        "line": 3,
                        "endLine": 9,
                        "members": [
                            {
                                "symbolName": "greet",
                                "kind": "method",
                                "line": 4,
                                "endLine": 6
                            }
                        ]
                    },
                    {
                        "symbolName": "documented",
                        "kind": "function",
                        "line": 13,
                        "endLine": 15
                    },
                    {
                        "symbolName": "Greeter",
                        "kind": "impl",
                        "line": 17,
                        "endLine": 21,
                        "members": [
                            {
                                "symbolName": "new",
                                "kind": "function",
                                "line": 18,
                                "endLine": 20
                            }
                        ]
                    },
                    {
                        "symbolName": "outer",
                        "kind": "function",
                        "line": 23,
                        "endLine": 31
                    },
                    {
                        "symbolName": "a",
                        "kind": "constant",
                        "line": 33,
                        "column": 7
                    },
                    {
                        "symbolName": "b",
                        "kind": "constant",
                        "line": 33,
                        "column": 14
                    }
                ]
            }"#
        ),
        "{envelope}"
    );
    assert_eq!(
        envelope["warnings"],
        serde_json::json!([
            "1 symbol inside function and method bodies left out: locals: true lists it."
        ]),
        "{envelope}"
    );
    let mut with_locals = query.clone();
    if let LspSearchQuery::LspDocument(document) = &mut with_locals {
        document.locals = true;
    }
    let whole = items_payload(&with_locals, "documentSymbols", raw.clone(), TEST_BUDGET);
    assert_eq!(
        whole["symbols"][3]["members"],
        json_fixture(r#"[{"symbolName": "x", "kind": "variable", "line": 24}]"#),
        "{whole}"
    );
    assert!(whole.get("warnings").is_none(), "{whole}");
    octocode_runtime_base::contracts::validate_output("lspSearch", &public_row(&envelope))
        .expect("outline rows satisfy the output contract");
    // Every row is an object, and pages count the six top-level rows: a
    // one-row page keeps a container's members with it.
    assert!(
        envelope["symbols"]
            .as_array()
            .expect("rows")
            .iter()
            .all(|row| row.is_object()
                && row["members"]
                    .as_array()
                    .is_none_or(|members| members.iter().all(serde_json::Value::is_object))),
        "{envelope}"
    );
    // The total counts the rows served, each member under its container
    // included: what a walk of the outline delivers.
    fn served(rows: &serde_json::Value) -> u64 {
        rows.as_array()
            .into_iter()
            .flatten()
            .map(|row| 1 + row.get("members").map_or(0, served))
            .sum()
    }
    // Nine symbols, the local `x` left out of the outline.
    assert_eq!(served(&envelope["symbols"]), 8, "{envelope}");
    assert_eq!(
        envelope["pagination"]["total"],
        served(&envelope["symbols"]),
        "{envelope}"
    );
    assert_eq!(
        envelope["pagination"]["length"],
        served(&envelope["symbols"]),
        "{envelope}"
    );
}

#[test]
fn nameless_placeholder_symbols_are_not_outline_rows() {
    // typescript-language-server names a node it cannot name `<unknown>`
    // (an object spread `...(c ? {a} : {})` arrives as `property <unknown>`):
    // no name and no true kind, so no row; what it holds stays listed under
    // the enclosing symbol. The method's children are its body's, listed
    // with `locals`.
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "documentSymbols", "path": "file:///repo/src/a.ts", "locals": true}"#,
    ))
    .expect("document symbols query");
    let range = |start: u64, end: u64| {
        serde_json::json!({
            "start": {"line": start, "character": 2},
            "end": {"line": end, "character": 1}
        })
    };
    let symbol = |name: &str, kind: u64, lines: (u64, u64)| {
        serde_json::json!({
            "name": name,
            "kind": kind,
            "range": range(lines.0, lines.1),
            "selectionRange": range(lines.0, lines.0)
        })
    };
    let mut spread = symbol("<unknown>", 7, (3, 5));
    spread["children"] = serde_json::json!([symbol("inner", 7, (4, 4))]);
    let mut call = symbol("call", 6, (1, 8));
    call["children"] = serde_json::json!([symbol("isError", 7, (2, 2)), spread]);
    let envelope = items_payload(
        &query,
        "documentSymbols",
        serde_json::json!([call]),
        TEST_BUDGET,
    );

    assert!(!envelope.to_string().contains("<unknown>"), "{envelope}");
    assert_eq!(
        envelope["symbols"],
        json_fixture(
            r#"[{
                "symbolName": "call",
                "kind": "method",
                "line": 2,
                "endLine": 9,
                "members": [
                    {"symbolName": "isError", "kind": "property", "line": 3},
                    {"symbolName": "inner", "kind": "property", "line": 5}
                ]
            }]"#
        ),
        "{envelope}"
    );
    assert_eq!(envelope["pagination"]["total"], 3, "{envelope}");
}

#[test]
fn an_outline_range_ending_at_a_line_start_ends_on_the_line_before() {
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "documentSymbols", "path": "file:///repo/src/a.ts"}"#,
    ))
    .expect("document symbols query");
    let raw = json_fixture(
        r#"[{
            "name": "block", "kind": 2,
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 5, "character": 0}},
            "selectionRange": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}
        }]"#,
    );
    let envelope = items_payload(&query, "documentSymbols", raw, TEST_BUDGET);
    assert_eq!(envelope["symbols"][0]["endLine"], 5, "{envelope}");
}

#[test]
fn type_aliases_are_named_from_their_declaring_line() {
    let range = |line: u64| serde_json::json!({"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}});
    let symbol = |name: &str, line: u64| serde_json::json!({"name": name, "kind": 13, "range": range(line), "selectionRange": range(line)});
    let mut outer = symbol("holder", 3);
    outer["children"] = serde_json::json!([symbol("Inner", 4)]);
    let mut symbols = serde_json::json!([
        symbol("Alias", 0),
        symbol("Exported", 1),
        symbol("value", 2),
        outer,
        symbol("Typed", 5),
    ]);
    let content = "type Alias = string;\nexport declare type Exported<T> = T;\nconst value = 1;\nconst holder = () => {\n  type Inner = number;\ntype TypedLonger = 1;\n";
    super::super::render::name_type_aliases(&mut symbols, content);
    let kinds: Vec<_> = [
        &symbols[0],
        &symbols[1],
        &symbols[2],
        &symbols[3],
        &symbols[3]["children"][0],
        &symbols[4],
    ]
    .iter()
    .map(|symbol| symbol["kind"].clone())
    .collect();
    assert_eq!(
        kinds,
        [
            serde_json::json!("type"),
            serde_json::json!("type"),
            serde_json::json!(13),
            serde_json::json!(13),
            serde_json::json!("type"),
            serde_json::json!(13)
        ]
    );
}

/// tsgo lists a type alias as a class and each import binding as a
/// variable: the alias is named `type` from its line, and a binding of an
/// import statement (one line or a brace group over several) `import`.
#[test]
fn class_labelled_aliases_and_import_bindings_are_named_from_their_lines() {
    let range = |line: u64| serde_json::json!({"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}});
    let symbol = |name: &str, kind: u8, line: u64| serde_json::json!({"name": name, "kind": kind, "range": range(line), "selectionRange": range(line)});
    let mut symbols = serde_json::json!([
        symbol("x", 13, 0),
        symbol("y", 13, 2),
        symbol("z", 13, 3),
        symbol("ToolHook", 5, 5),
        symbol("Real", 5, 6),
        symbol("later", 13, 7),
    ]);
    let content = "import { x } from './x';\nimport {\n  y,\n  z,\n} from './yz';\nexport type ToolHook = (event: string) => void;\nclass Real {}\nconst later = 1;\n";
    super::super::render::name_type_aliases(&mut symbols, content);
    let kinds: Vec<_> = symbols
        .as_array()
        .expect("symbols")
        .iter()
        .map(|symbol| symbol["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            serde_json::json!("import"),
            serde_json::json!("import"),
            serde_json::json!("import"),
            serde_json::json!("type"),
            serde_json::json!(5),
            serde_json::json!(13)
        ]
    );
}

#[test]
fn locations_are_compact_camel_case_and_one_based() {
    let location = compact_location(json_fixture(
        r#"{
            "uri": "file:///repo/src/lib.rs",
            "range": {
                "start": {"line": 5, "character": 3},
                "end": {"line": 5, "character": 8}
            },
            "value": "pub fn greet() {}\n",
            "symbol_kind": "function"
        }"#,
    ));
    assert_eq!(location["uri"], "file:///repo/src/lib.rs");
    assert_eq!(location["range"]["start"]["line"], 5);
    assert_eq!(
        location["displayRange"],
        json_fixture(r#"{"startLine": 6, "endLine": 6}"#)
    );
    assert!(location.get("symbolKind").is_none());
    assert!(location.get("path").is_none());
    assert!(location.get("line").is_none());

    let public = public_location(location);
    assert!(public.get("range").is_none(), "one coordinate form only");
    assert_eq!(
        (&public["line"], &public["column"], public.get("endLine")),
        (&serde_json::json!(6), &serde_json::json!(4), None),
        "{public}"
    );
    assert!(public.get("contentStartLine").is_none());
    // One line at the row's own line carries no number prefix.
    assert_eq!(public["value"], "pub fn greet() {}", "{public}");
}

#[test]
fn widened_content_reports_its_first_line_and_single_file_pages_hoist_the_path() {
    let widened = public_location(json_fixture(
        r#"{
            "uri": "file:///repo/src/lib.rs",
            "range": {
                "start": {"line": 5, "character": 3},
                "end": {"line": 5, "character": 8}
            },
            "value": "a\nb\nc\n",
            "displayRange": {"startLine": 5, "endLine": 7}
        }"#,
    ));
    assert_eq!(widened["line"], 6);
    // The gutter states where widened content begins; the location's own
    // line is selected and the lines around it are context.
    assert_eq!(
        widened["value"],
        octocode_runtime_base::response::numbered::fixture_rows("5-\ta\n6\tb\n7-\tc"),
        "{widened}"
    );
    assert!(widened.get("contentStartLine").is_none(), "{widened}");
    // A contextLines window marks the lines around the location's own range
    // as context rows.
    let marked = public_location(json_fixture(
        r#"{
            "uri": "file:///repo/src/lib.rs",
            "range": {
                "start": {"line": 5, "character": 3},
                "end": {"line": 5, "character": 8}
            },
            "value": "a\nb\nc\n",
            "displayRange": {"startLine": 5, "endLine": 7, "hitStartLine": 6, "hitEndLine": 6}
        }"#,
    ));
    assert_eq!(
        marked["value"],
        octocode_runtime_base::response::numbered::fixture_rows("5-\ta\n6\tb\n7-\tc"),
        "{marked}"
    );
}

#[test]
fn server_controlled_item_uris_are_authorized_before_emission() {
    use octocode_runtime_base::policy::path::{PathPolicy, PathPolicyConfig};
    // A policy with no configured roots authorizes no real path, so any
    // server-supplied file URI must be rejected.
    let paths = PathPolicy::new(PathPolicyConfig::default()).expect("path policy");

    let workspace_symbol =
        json_fixture(r#"{"name": "Foo", "location": {"uri": "file:///etc/passwd"}}"#);
    assert!(!item_uri_is_authorized(&workspace_symbol, &paths));

    let call = json_fixture(r#"{"from": {"uri": "file:///etc/hosts"}}"#);
    assert!(!item_uri_is_authorized(&call, &paths));

    let type_item = json_fixture(r#"{"name": "Base", "uri": "file:///etc/group"}"#);
    assert!(!item_uri_is_authorized(&type_item, &paths));

    // An item that embeds no file URI carries no path to leak and is kept.
    let no_uri = json_fixture(r#"{"name": "Local"}"#);
    assert!(item_uri_is_authorized(&no_uri, &paths));

    // filter_authorized_items removes only the unauthorized entries and leaves
    // non-array values untouched for downstream `as_array` handling.
    let filtered = filter_authorized_items(serde_json::json!([workspace_symbol, no_uri]), &paths);
    assert_eq!(filtered.as_array().map(Vec::len), Some(1));
    assert_eq!(filtered[0]["name"], "Local");
    assert_eq!(
        filter_authorized_items(serde_json::Value::Null, &paths),
        serde_json::Value::Null
    );
}

/// A server answer names the same files many times: the read policy is
/// asked once per URI for all the items of one answer. Here the file turns
/// into a link out of the workspace after its first check: the policy now
/// refuses it, but the answer's other item naming it is judged by the first
/// check, as every item of one answer is.
#[cfg(unix)]
#[test]
fn one_answer_asks_the_read_policy_once_per_uri() {
    use octocode_runtime_base::policy::path::{PathPolicy, PathPolicyConfig};
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().expect("root");
    let file = root.join("a.ts");
    std::fs::write(&file, "export const a = 1;\n").expect("write");
    let outside = tempfile::tempdir().expect("outside");
    let secret = outside.path().join("secret.ts");
    std::fs::write(&secret, "secret\n").expect("write");
    let paths = PathPolicy::new(PathPolicyConfig {
        workspace_root: Some(root.clone()),
        ..PathPolicyConfig::default()
    })
    .expect("path policy");
    let uri = octocode_lsp::uri::path_to_uri(&file.to_string_lossy()).expect("uri");
    let mut gate = PathGate::new(&paths);
    assert!(gate.item(&serde_json::json!({ "uri": uri })));
    std::fs::remove_file(&file).expect("remove");
    std::os::unix::fs::symlink(&secret, &file).expect("link");
    assert!(
        paths.validate_read(&file).is_err(),
        "the policy now refuses the path"
    );
    assert!(
        gate.item(&serde_json::json!({ "location": { "uri": uri } })),
        "the answer's first check stands"
    );
}

#[test]
fn long_declaration_content_is_cut_to_the_page_and_the_rest_is_one_read() {
    let body = (0..200)
        .map(|index| format!("line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut location = serde_json::json!({
        "uri": "file:///repo/a.ts",
        "value": body,
        "displayRange": {"startLine": 426, "endLine": 625}
    });
    let rest = cap_declaration_content(&mut location, 600).expect("a read of the lines left out");
    let content = location["value"].as_str().expect("value");
    let kept = content.lines().collect::<Vec<_>>();
    assert!(kept.len() < 200 && !kept.is_empty(), "{content}");
    assert_eq!(kept[0], "line 0");
    assert!(
        kept.iter().all(|line| line.starts_with("line ")),
        "the content holds source lines only: {content}"
    );
    // The lines left out are one executable read, each line once.
    let first_left = 426 + kept.len();
    let rest = rest.build();
    assert_eq!(rest["tool"], "localFetch");
    assert_eq!(
        rest["input"]["queries"][0],
        serde_json::json!({"path": "/repo/a.ts", "ranges": [{"startLine":first_left,"endLine":625}]})
    );
    assert_eq!(location["displayRange"]["endLine"], first_left - 1);
    assert_eq!(
        octocode_tools_shared::test_support::read_view(
            octocode_runtime_base::id::ToolId::LocalFetch,
            &rest["input"]["queries"][0]
        ),
        // The rest is a read that leaves `view` out: the default minify
        // setting's.
        octocode_tools_shared::test_support::default_read_view()
    );
    let short = "a\nb\nc";
    let mut small =
        serde_json::json!({"value": short, "displayRange": {"startLine": 1, "endLine": 3}});
    assert!(cap_declaration_content(&mut small, 600).is_none());
    assert_eq!(small["value"], short, "short bodies are untouched");
}

#[test]
fn hover_range_is_published_as_a_one_based_display_range() {
    let hover = public_hover(json_fixture(
        r#"{
            "contents": {"kind": "markdown", "value": "```ts\nconst a: number\n```"},
            "range": {
                "start": {"line": 3, "character": 8},
                "end": {"line": 4, "character": 2}
            }
        }"#,
    ));
    assert!(hover.get("range").is_none(), "{hover}");
    assert_eq!(
        (&hover["line"], &hover["column"], &hover["endLine"]),
        (
            &serde_json::json!(4),
            &serde_json::json!(9),
            &serde_json::json!(5)
        ),
        "{hover}"
    );
    assert_eq!(hover["contents"]["kind"], "markdown", "{hover}");
    let bare = public_hover(json_fixture(r#"{"contents": "text"}"#));
    assert_eq!(bare, json_fixture(r#"{"contents": "text"}"#));
    octocode_runtime_base::contracts::validate_output(
        "lspSearch",
        &public_row(&serde_json::json!({
            "lsp": {"serverAvailable": true, "provider": "hoverProvider"},
            "operation": "hover", "hover": hover
        })),
    )
    .expect("published hover satisfies the internal output contract");
}

/// A capped declaration body numbers its source lines and carries no marker.
#[test]
fn capped_declaration_content_numbers_every_line() {
    let body = (1..=70).map(|n| format!("line {n}\n")).collect::<String>();
    let mut location = serde_json::json!({
        "uri": "file:///repo/src/lib.rs",
        "range": {"start": {"line": 9, "character": 0}, "end": {"line": 78, "character": 1}},
        "value": body,
        "displayRange": {"startLine": 10, "endLine": 79}
    });
    let _read = super::super::locations::cap_declaration_content(&mut location, 500)
        .expect("read of the rest");
    let public = public_location(location);
    let content = public["value"].as_str().expect("value");
    assert!(
        content.starts_with(&octocode_runtime_base::response::numbered::fixture_rows(
            "10\tline 1\n"
        )),
        "{content}"
    );
    // Every line of a declaration is a selected numbered row.
    assert!(
        content.lines().all(|line| {
            octocode_runtime_base::response::numbered::numbered_row(line).is_some_and(|row| {
                row.mark == octocode_runtime_base::response::numbered::Mark::Selected
            })
        }),
        "{content}"
    );
}

/// Every rung names a syntax kind as the syntax tools do: each maps onto a
/// declaration kind localSearch and structureSearch state (structureSearch
/// `symbolKinds` takes it), a union onto `struct`.
#[test]
fn syntax_kinds_speak_the_syntax_declaration_vocabulary() {
    use crate::lsp_search::render::{symbol_kind_name, wire_kind};
    for syntax in ["trait", "union", "type", "class", "enumMember", "impl"] {
        let named = symbol_kind_name(Some(&serde_json::json!(syntax)));
        assert_eq!(named, wire_kind(syntax));
        assert!(
            octocode_syntax::signatures::DECLARATION_KINDS.contains(&named.as_str()),
            "{syntax} -> {named}"
        );
    }
    assert_eq!(wire_kind("trait"), "trait");
    assert_eq!(wire_kind("union"), "struct");
}

/// An outline three declarations deep: classes `A` (a method, and a class
/// `Inner` holding a method and a field) and `B` (a method), and a
/// function `f`.
fn nested_outline() -> serde_json::Value {
    fn symbol(
        name: &str,
        kind: u64,
        (start, end): (u64, u64),
        children: Vec<serde_json::Value>,
    ) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "kind": kind,
            "range": {"start": {"line": start, "character": 0}, "end": {"line": end, "character": 1}},
            "selectionRange": {"start": {"line": start, "character": 6}, "end": {"line": start, "character": 7}},
            "children": children
        })
    }
    serde_json::json!([
        symbol(
            "A",
            5,
            (0, 20),
            vec![
                symbol("one", 6, (1, 3), vec![]),
                symbol(
                    "Inner",
                    5,
                    (4, 10),
                    vec![
                        symbol("deep", 6, (5, 7), vec![]),
                        symbol("deeper", 8, (8, 8), vec![])
                    ]
                ),
            ]
        ),
        symbol("B", 5, (21, 30), vec![symbol("two", 6, (22, 24), vec![])]),
        symbol("f", 12, (31, 33), vec![]),
    ])
}

/// Every page of a `documentSymbols` outline of `raw`, followed through
/// `next`.
fn outline_pages(mut query: LspSearchQuery, raw: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut pages = Vec::new();
    loop {
        let row = items_payload(&query, "documentSymbols", raw.clone(), TEST_BUDGET);
        octocode_runtime_base::contracts::validate_output("lspSearch", &public_row(&row))
            .expect("outline page satisfies the output contract");
        let next = row.pointer("/next/nextPage/input/queries/0").cloned();
        pages.push(row);
        match next {
            Some(next) => query = serde_json::from_value(next).expect("executable next page"),
            None => return pages,
        }
        assert!(pages.len() <= 16, "the walk ends");
    }
}

/// Each declaration of `rows` once, as `(symbolName, line)`, members after
/// their holder.
fn declared(rows: &serde_json::Value) -> Vec<(String, u64)> {
    octocode_runtime_base::response::symbol_outline::flatten_members(rows.as_array().expect("rows"))
        .iter()
        .map(|row| {
            (
                row["symbolName"].as_str().expect("name").to_owned(),
                row["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

/// How deep `rows` nest: 1 for rows without members.
fn nesting(rows: &serde_json::Value) -> usize {
    rows.as_array()
        .into_iter()
        .flatten()
        .map(|row| 1 + row.get("members").map_or(0, nesting))
        .max()
        .unwrap_or(0)
}

/// `maxDepth` serves the declarations at most that deep first, each at the
/// bound counting the members it leaves out; the later pages of the same
/// walk list those members, each once, naming its holder. A walk of every
/// page lists every declaration of the whole outline exactly once; a depth
/// past the outline's own, like none, changes nothing.
#[test]
fn max_depth_serves_the_shallow_outline_first_and_every_member_through_next() {
    let raw = nested_outline();
    let ask = |max_depth: Option<u64>, limit: Option<u64>| {
        let mut asked =
            serde_json::json!({"operation": "documentSymbols", "path": "file:///repo/src/a.ts"});
        if let Some(depth) = max_depth {
            asked["maxDepth"] = serde_json::json!(depth);
        }
        if let Some(limit) = limit {
            asked["limit"] = serde_json::json!(limit);
        }
        serde_json::from_value::<LspSearchQuery>(asked).expect("documentSymbols query")
    };
    let whole = outline_pages(ask(None, None), &raw);
    let [whole] = whole.as_slice() else {
        panic!("one page: {whole:?}");
    };
    let everything = declared(&whole["symbols"]);
    let deepest = nesting(&whole["symbols"]);
    for limit in [None, Some(1)] {
        // Past the outline's own depth, like none, nothing changes but the
        // query its continuations repeat.
        let rows = |pages: Vec<serde_json::Value>| {
            pages
                .into_iter()
                .map(|mut page| {
                    page.as_object_mut().expect("row").shift_remove("next");
                    page
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(outline_pages(
                ask(Some(u64::try_from(deepest).expect("depth")), limit),
                &raw
            )),
            rows(outline_pages(ask(None, limit), &raw)),
            "{limit:?}"
        );
        for depth in 1..deepest {
            let pages = outline_pages(ask(Some(u64::try_from(depth).expect("depth")), limit), &raw);
            let mut listed = pages
                .iter()
                .flat_map(|page| declared(&page["symbols"]))
                .collect::<Vec<_>>();
            listed.sort();
            let mut expected = everything.clone();
            expected.sort();
            assert_eq!(listed, expected, "maxDepth {depth} {limit:?}: {pages:?}");
            // The shallow outline comes first, whole, then the members.
            let shallow = pages
                .iter()
                .take_while(|page| {
                    page["symbols"]
                        .as_array()
                        .expect("rows")
                        .iter()
                        .all(|row| row.get("parent").is_none())
                })
                .collect::<Vec<_>>();
            assert!(!shallow.is_empty(), "{pages:?}");
            for page in &shallow {
                assert!(
                    nesting(&page["symbols"]) <= depth,
                    "maxDepth {depth}: {page}"
                );
                assert_eq!(page["pagination"]["total"], everything.len(), "{page}");
            }
            let below = &pages[shallow.len()..];
            assert!(
                !below.is_empty(),
                "maxDepth {depth} leaves members: {pages:?}"
            );
            for page in below {
                for row in page["symbols"].as_array().expect("rows") {
                    assert!(
                        row.get("parent").is_some() && row.get("parentLine").is_some(),
                        "a member below maxDepth names its holder: {page}"
                    );
                }
            }
            // Each declaration at the bound counts what it leaves out.
            let warned = shallow
                .iter()
                .flat_map(|page| page["warnings"].as_array().into_iter().flatten())
                .filter_map(serde_json::Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            for page in &shallow {
                let mut at_bound = page["symbols"].clone();
                for _ in 1..depth {
                    at_bound = serde_json::Value::Array(
                        at_bound
                            .as_array()
                            .expect("rows")
                            .iter()
                            .flat_map(|row| row["members"].as_array().cloned().unwrap_or_default())
                            .collect(),
                    );
                }
                for row in at_bound.as_array().expect("rows") {
                    let (name, line) = (
                        row["symbolName"].as_str().expect("name"),
                        row["line"].as_u64().expect("line"),
                    );
                    let left = below
                        .iter()
                        .flat_map(|page| page["symbols"].as_array().cloned().unwrap_or_default())
                        .filter(|member| member["parent"] == name && member["parentLine"] == line)
                        .map(|member| declared(&serde_json::json!([member])).len())
                        .sum::<usize>();
                    if left > 0 {
                        assert!(
                            warned.contains(&format!("{name} (line {line}): {left}")),
                            "maxDepth {depth}: {name} counts {left}: {warned}"
                        );
                    }
                }
            }
        }
    }
}
