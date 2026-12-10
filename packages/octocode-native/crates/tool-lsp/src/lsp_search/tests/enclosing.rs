//! Location rows name the declaration around them, listed once per file
//! group, and a type's `Self` sites fold into one row per impl block.
use super::*;

const SOURCE: &str = "pub struct ToolError {\n    code: u32,\n}\n\nimpl ToolError {\n    pub fn new(code: u32) -> Self {\n        Self { code }\n    }\n\n    pub fn other() -> Self {\n        Self::new(1)\n    }\n}\n\nfn use_it() -> ToolError {\n    let a = ToolError::new(2);\n    let b = ToolError::other();\n    a\n}\n";

/// The zero-based site of the `occurrence`th `word` on zero-based `line`.
fn site(uri: &str, line: u64, word: &str, occurrence: usize) -> serde_json::Value {
    let text = SOURCE.lines().nth(line as usize).expect("line");
    let at = text.match_indices(word).nth(occurrence).expect("word").0 as u64;
    serde_json::json!({
        "uri": uri,
        "range": {"start": {"line": line, "character": at}, "end": {"line": line, "character": at + word.len() as u64}}
    })
}

async fn references(
    rows: Vec<serde_json::Value>,
    root: &std::path::Path,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
) -> serde_json::Value {
    let uri =
        octocode_lsp::uri::path_to_uri(&root.join("error.rs").to_string_lossy()).expect("uri");
    let q = query(serde_json::json!({
        "operation": "references", "path": uri, "symbolName": "ToolError", "line": 1,
        "contextLines": {"before": 0, "after": 0}
    }));
    locations(
        &q,
        &mut SourceCache::new(paths),
        "references",
        "referencesProvider",
        rows,
        TEST_BUDGET,
        &octocode_runtime_base::security::ContentSecurity::new(),
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn each_row_names_its_enclosing_declaration_once_per_file() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("error.rs"), SOURCE).expect("error.rs");
    let uri =
        octocode_lsp::uri::path_to_uri(&root.join("error.rs").to_string_lossy()).expect("uri");
    let rows = vec![
        site(&uri, 0, "ToolError", 0),
        site(&uri, 4, "ToolError", 0),
        site(&uri, 14, "ToolError", 0),
        site(&uri, 15, "ToolError", 0),
        site(&uri, 16, "ToolError", 0),
    ];
    let result = references(rows, &root, &paths).await;
    let file = &result["files"][0];
    let declarations = file["declarations"].as_array().expect("declarations");
    let named = |index: &serde_json::Value| {
        let entry = &declarations[usize::try_from(index.as_u64().expect("index")).expect("index")];
        (
            entry["symbolName"].as_str().expect("name").to_owned(),
            entry["line"].as_u64().expect("line"),
            entry["endLine"].as_u64().expect("end"),
        )
    };
    let matches = file["matches"].as_array().expect("matches");
    assert_eq!(matches.len(), 5, "{result}");
    // The struct's own name and the impl header sit in no declaration but
    // their own, which each names as its declaration; the three uses in
    // `use_it` share its one entry.
    for row in &matches[..2] {
        assert!(row.get("enclosing").is_none(), "{row}");
    }
    assert_eq!(
        named(&matches[0]["declaration"]),
        ("ToolError".to_owned(), 1, 3)
    );
    assert_eq!(named(&matches[1]["declaration"]).1, 5, "{result}");
    for row in &matches[2..] {
        assert_eq!(
            named(&row["enclosing"]),
            ("use_it".to_owned(), 15, 19),
            "{row}"
        );
        assert!(row.get("declaration").is_none(), "{row}");
    }
    assert_eq!(
        declarations.len(),
        3,
        "each declaration listed once: {result}"
    );
    let keys = file.as_object().expect("file").keys().collect::<Vec<_>>();
    assert_eq!(
        keys,
        ["path", "declarations", "matches"],
        "declarations precede matches"
    );
    octocode_runtime_base::contracts::validate_output("lspSearch", &public_row(&result))
        .expect("enclosing rows satisfy the output contract");
}

#[tokio::test(flavor = "current_thread")]
async fn self_sites_fold_into_one_row_per_impl_block() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("error.rs"), SOURCE).expect("error.rs");
    let uri =
        octocode_lsp::uri::path_to_uri(&root.join("error.rs").to_string_lossy()).expect("uri");
    let selfish = |line: u64, occurrence: usize| {
        let mut row = site(&uri, line, "Self", occurrence);
        row["role"] = serde_json::json!("self");
        row
    };
    let rows = vec![
        site(&uri, 4, "ToolError", 0),
        selfish(5, 0),
        selfish(6, 0),
        selfish(9, 0),
        selfish(10, 0),
        site(&uri, 15, "ToolError", 0),
    ];
    let result = references(rows, &root, &paths).await;
    assert_eq!(result["matchCount"], 6, "every site counts: {result}");
    let matches = location_rows(&result);
    assert_eq!(matches.len(), 3, "{result}");
    let folded = &matches[1];
    assert_eq!(folded["role"], "self", "{folded}");
    assert_eq!(folded["line"], 5, "the impl block's name line: {folded}");
    assert_eq!(folded["endLine"], 13, "{folded}");
    assert!(folded.get("value").is_none(), "{folded}");
    assert!(folded.get("column").is_none(), "{folded}");
    assert_eq!(
        folded["sites"],
        serde_json::json!([
            {"line": 6, "column": 30},
            {"line": 7, "column": 9},
            {"line": 10, "column": 23},
            {"line": 11, "column": 9}
        ])
    );
    octocode_runtime_base::contracts::validate_output("lspSearch", &public_row(&result))
        .expect("folded self rows satisfy the output contract");
}

/// Characters a row's file groups publish: each path as the response shows
/// it, relative to the workspace `root`.
fn published(row: &serde_json::Value, root: &std::path::Path) -> usize {
    let mut files = row["files"].clone();
    for file in files.as_array_mut().into_iter().flatten() {
        let path = file["path"].as_str().unwrap_or_default();
        let shown = std::path::Path::new(path)
            .strip_prefix(root)
            .map(|relative| relative.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_owned());
        file["path"] = serde_json::json!(shown);
    }
    let mut stated = serde_json::Map::new();
    stated.insert("files".into(), files);
    octocode_runtime_base::response::hoist::apply_on(
        octocode_runtime_base::id::ToolId::LspSearch,
        &mut stated,
    );
    octocode_engine::json_size::utf16_units(&stated["files"]).expect("size")
}

/// A page is priced as it publishes: its path once per file group, so many
/// short rows of one file fill one page instead of a fraction of it.
#[tokio::test(flavor = "current_thread")]
async fn rows_of_one_file_are_priced_without_their_path() {
    let (_dir, root, paths) = temp_workspace();
    let deep = root.join("a/very/deeply/nested/directory/of/the/workspace/for/paths");
    std::fs::create_dir_all(&deep).expect("dirs");
    let text = "x();\n".repeat(400);
    std::fs::write(deep.join("calls.ts"), &text).expect("calls.ts");
    let uri =
        octocode_lsp::uri::path_to_uri(&deep.join("calls.ts").to_string_lossy()).expect("uri");
    let rows = (0..400u64)
        .map(|line| {
            serde_json::json!({
                "uri": uri,
                "range": {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}
            })
        })
        .collect::<Vec<_>>();
    let q = query(serde_json::json!({
        "operation": "references", "path": uri, "symbolName": "x", "line": 1,
        "contextLines": {"before": 0, "after": 0}
    }));
    let budget = 4_000;
    let result = locations(
        &q,
        &mut SourceCache::new(&paths),
        "references",
        "referencesProvider",
        rows,
        budget,
        &octocode_runtime_base::security::ContentSecurity::new(),
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .await;
    let served = location_rows(&result).len();
    let published = published(&result, &root);
    // The next row would not fit: the page holds all a published page can.
    let one_row = published / served;
    assert!(
        published <= budget,
        "{published} > {budget}: {served} rows, the first {}",
        result["files"][0]["matches"][0]
    );
    assert!(
        published + 2 * one_row > budget,
        "{served} rows publish {published} of {budget}"
    );
}

/// A file of 300,000 lines with a megabyte line: every page stays within
/// its budget, the megabyte line's hit is on page 1 with its place and its
/// declaration, served as a byte window, and the walk reaches every hit
/// exactly once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_huge_file_and_a_megabyte_line_page_within_the_budget() {
    let (_dir, root, paths) = temp_workspace();
    let file = root.join("huge.ts");
    let long = format!("  const wide = '{}'; x();", "a".repeat(1 << 20));
    let mut text = format!("function big() {{\n{long}\n");
    for _ in 0..300_000 {
        text.push_str("  x();\n");
    }
    text.push_str("}\n");
    std::fs::write(&file, &text).expect("huge.ts");
    let uri = octocode_lsp::uri::path_to_uri(&file.to_string_lossy()).expect("uri");
    // Each site carries its line, as the engine reads it.
    let at = |line: u64, character: u64, value: &str| serde_json::json!({"uri": uri, "value": value, "range": {"start": {"line": line, "character": character}, "end": {"line": line, "character": character + 1}}});
    let wide_column = long.rfind("x();").expect("call") as u64;
    let found = std::iter::once(at(1, wide_column, &long))
        .chain((0..300).map(|n| at(2 + n * 1_000, 2, "  x();")))
        .collect::<Vec<_>>();
    let mut current = query(
        octocode_runtime_base::contracts::validate_query(
            "lspSearch",
            serde_json::json!({"operation":"references","path":file,"symbolName":"x","line":2,"contextLines":{"before":0,"after":0}}),
        )
        .expect("query"),
    );
    let budget = 8_000;
    let mut lines = Vec::new();
    let mut pages = 0;
    loop {
        let row = locations(
            &current,
            &mut SourceCache::new(&paths),
            "references",
            "referencesProvider",
            found.clone(),
            budget,
            &octocode_runtime_base::security::ContentSecurity::new(),
            &octocode_runtime_base::execution::cancel::NeverCancel,
        )
        .await;
        pages += 1;
        let rows = location_rows(&row);
        let published = published(&row, &root);
        assert!(
            published <= budget,
            "page {pages}: {published} > {budget}: {} rows, the first {}",
            rows.len(),
            rows[0].to_string().chars().take(300).collect::<String>()
        );
        if pages == 1 {
            let wide = &rows[0];
            assert_eq!(wide["line"], 2, "{wide}");
            assert_eq!(wide["column"].as_u64(), Some(wide_column + 1), "{wide}");
            assert!(
                wide["value"]
                    .as_str()
                    .is_some_and(|value| value.len() < budget),
                "a byte window of the megabyte line"
            );
            assert_eq!(
                row["files"][0]["declarations"],
                serde_json::json!([{"symbolName": "big", "kind": "function", "line": 1, "endLine": 300_003}])
            );
            assert_eq!(wide["enclosing"], 0, "{wide}");
        }
        lines.extend(rows.iter().map(|item| item["line"].as_u64().expect("line")));
        let Some(call) = row.pointer("/next/nextPage/input/queries/0") else {
            break;
        };
        current = query(
            octocode_runtime_base::contracts::validate_built_query("lspSearch", call.clone())
                .expect("saved row"),
        );
        assert!(pages < 301, "finite pages");
    }
    let expected = std::iter::once(2)
        .chain((0..300).map(|n| 3 + n * 1_000))
        .collect::<Vec<_>>();
    assert_eq!(lines, expected, "every hit exactly once");
    assert!(pages > 1);
}

/// Hits on one line are one row with every hit in `sites`; the answer's
/// pagination counts hits, as `matchCount` does.
#[tokio::test(flavor = "current_thread")]
async fn hits_on_one_line_are_one_row_and_pages_count_hits() {
    let (_dir, root, paths) = temp_workspace();
    let text = "fn x() -> u32 { 1 }\nfn y() -> u32 { x() + x() }\nfn z() -> u32 { x() }\n";
    std::fs::write(root.join("lib.rs"), text).expect("lib.rs");
    let uri = octocode_lsp::uri::path_to_uri(&root.join("lib.rs").to_string_lossy()).expect("uri");
    let at = |line: u64, character: u64| {
        let mut site = serde_json::json!({"uri": uri, "range": {"start": {"line": line, "character": character}, "end": {"line": line, "character": character + 1}}});
        site["role"] = serde_json::json!("call");
        site
    };
    let q = query(serde_json::json!({
        "operation": "references", "path": uri, "symbolName": "x", "line": 1,
        "contextLines": {"before": 0, "after": 0}
    }));
    let result = locations(
        &q,
        &mut SourceCache::new(&paths),
        "references",
        "referencesProvider",
        vec![at(1, 16), at(1, 22), at(2, 16)],
        TEST_BUDGET,
        &octocode_runtime_base::security::ContentSecurity::new(),
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .await;
    let rows = location_rows(&result);
    assert_eq!(rows.len(), 2, "{result}");
    assert_eq!(
        rows[0]["sites"],
        serde_json::json!([{"line": 2, "column": 17}, {"line": 2, "column": 23}]),
        "{result}"
    );
    assert!(rows[0].get("column").is_none(), "{result}");
    assert_eq!(result["matchCount"], 3, "{result}");
    assert_eq!(result["pagination"]["total"], 3, "{result}");
    assert_eq!(result["pagination"]["length"], 3, "{result}");
}

/// On a minified line, each hit names the declaration at its own offset,
/// and a row whose link starts its declaration far before the hit shows the
/// hit: its window starts at the hit's offset, not the line's start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_line_hit_names_and_shows_what_is_at_its_offset() {
    let (_dir, root, paths) = temp_workspace();
    let filler = "q".repeat(1 << 20);
    let text = format!("function a(){{x()}}function b(){{const s='{filler}';x()}}\n");
    std::fs::write(root.join("min.js"), &text).expect("min.js");
    let uri = octocode_lsp::uri::path_to_uri(&root.join("min.js").to_string_lossy()).expect("uri");
    let line = text.lines().next().expect("line").to_owned();
    let hits = line
        .match_indices("x()")
        .map(|(at, _)| at as u64)
        .collect::<Vec<_>>();
    let rows = hits
        .iter()
        .map(|&at| {
            serde_json::json!({
                "uri": uri, "value": line, "role": "call",
                "displayRange": {"startLine": 1, "endLine": 1, "startCharacter": 1},
                "range": {"start": {"line": 0, "character": at}, "end": {"line": 0, "character": at + 1}}
            })
        })
        .collect::<Vec<_>>();
    let q = query(serde_json::json!({
        "operation": "references", "path": uri, "symbolName": "x", "line": 1
    }));
    // Every page of the walk: the wide row is a page of its own.
    let mut current = q.clone();
    let mut named = Vec::new();
    let mut served = Vec::new();
    loop {
        let result = locations(
            &current,
            &mut SourceCache::new(&paths),
            "references",
            "referencesProvider",
            rows.clone(),
            8_000,
            &octocode_runtime_base::security::ContentSecurity::new(),
            &octocode_runtime_base::execution::cancel::NeverCancel,
        )
        .await;
        let file = &result["files"][0];
        for row in location_rows(&result) {
            let index = row["enclosing"].as_u64().expect("enclosing") as usize;
            named.push(
                file["declarations"][index]["symbolName"]
                    .as_str()
                    .expect("name")
                    .to_owned(),
            );
            served.push(row);
        }
        let Some(call) = result.pointer("/next/nextPage/input/queries/0") else {
            break;
        };
        current = query(
            octocode_runtime_base::contracts::validate_built_query("lspSearch", call.clone())
                .expect("saved row"),
        );
    }
    assert_eq!(named, ["a", "b"]);
    let far = &served[1];
    let shown = far["value"].as_str().expect("value");
    assert!(
        shown.contains(&octocode_runtime_base::response::numbered::fixture_rows(
            "1\tx()}"
        )),
        "the window starts at the hit: {}",
        shown.chars().take(200).collect::<String>()
    );
}

/// A workspace symbol whose server range names only the name line states
/// its declaration's end line, read from its file's declarations.
#[tokio::test(flavor = "current_thread")]
async fn a_workspace_symbol_states_its_end_line() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(
        root.join("lib.ts"),
        "const a = 1;\nexport function f() {\n  return a;\n}\n",
    )
    .expect("lib.ts");
    let path = root.join("lib.ts").to_string_lossy().into_owned();
    let mut rows =
        vec![serde_json::json!({"symbolName": "f", "kind": "function", "path": path, "line": 2})];
    super::super::locations::state_end_lines(
        &mut rows,
        &mut SourceCache::new(&paths),
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
    .await;
    assert_eq!(rows[0]["endLine"], 4, "{rows:?}");
}
