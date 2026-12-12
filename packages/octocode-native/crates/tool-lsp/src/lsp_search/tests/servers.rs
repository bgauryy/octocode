//! Language servers and workspace roots: launch reports, inferred roots,
//! start-failure receipts and workspace-relative paths.

use super::*;
use octocode_test_support::json_fixture;

/// A user server for `extension` launched by `command`, through a config
/// file written under `dir`.
#[cfg(unix)]
fn user_server(
    dir: &std::path::Path,
    extension: &str,
    command: &str,
) -> super::super::LspExecutionConfig {
    let config = dir.join("lsp-servers.json");
    std::fs::write(
        &config,
        serde_json::json!({"languageServers": {extension: {
            "command": command, "args": [], "languageId": "plaintext"
        }}})
        .to_string(),
    )
    .expect("config");
    super::super::LspExecutionConfig {
        octocode_home: Some(dir.to_path_buf()),
        ..super::super::LspExecutionConfig::with_path()
    }
}

/// An executable stand-in server: never started by these tests.
#[cfg(unix)]
fn executable(path: &std::path::Path) -> String {
    crate::lsp_search::tests::write_executable(path, b"#!/bin/sh\n");
    path.to_string_lossy().into_owned()
}

#[cfg(unix)]
async fn run_row(
    row: serde_json::Value,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    execution: &super::super::LspExecutionConfig,
) -> serde_json::Value {
    super::super::execute(
        query(row),
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &fake_server_pool(),
        paths,
        execution,
        None,
        crate::lsp_search::test_answers(),
    )
    .await
    .expect("row")
}

/// A source over the LSP bound is refused, and the refusal reaches its text:
/// an executable localFetch of the file, never a dead end.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn an_oversized_source_is_refused_with_a_read_of_it() {
    let (_dir, root, paths) = temp_workspace();
    let file = root.join("bundle.min.ts");
    let handle = std::fs::File::create(&file).expect("source");
    handle
        .set_len(octocode_lsp::MAX_LSP_SOURCE_BYTES + 1)
        .expect("size");
    let row = serde_json::json!({
        "operation": "documentSymbols", "path": file.to_string_lossy()
    });
    let result = run_row(row, &paths, &super::super::LspExecutionConfig::with_path()).await;
    assert_eq!(result["errorCode"], "fileTooLarge", "{result}");
    let read =
        octocode_runtime_base::test_support::checks::related_call(&result, "localFetch", |_| true);
    assert_eq!(read["tool"], "localFetch", "{result}");
    assert_eq!(
        read["input"]["queries"][0]["path"],
        file.to_string_lossy().as_ref(),
        "{result}"
    );
}

/// An anchor that resolves nowhere starts no server; the row still says
/// whether the configured server would launch.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn an_unresolved_anchor_reports_whether_its_server_would_launch() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("a.ts"), "const a = 1;\n").expect("file");
    let installed = executable(&root.join("server"));
    let missing = root.join("missing-server").to_string_lossy().into_owned();
    for (command, available) in [(installed, true), (missing, false)] {
        let row = serde_json::json!({
            "operation": "hover", "path": root.join("a.ts").to_string_lossy(),
            "symbolName": "absent", "line": 1
        });
        let result = run_row(row, &paths, &user_server(&root, ".ts", &command)).await;
        assert_eq!(result["errorCode"], "notFound", "{result}");
        // The level says it: absent (server) when the server would launch,
        // text when none would; no flag repeats it.
        assert!(result.pointer("/lsp/serverAvailable").is_none(), "{result}");
        assert_eq!(
            result
                .pointer("/lsp/level")
                .and_then(serde_json::Value::as_str)
                == Some("text"),
            !available,
            "{command}: {result}"
        );
    }
}

/// From a member crate, the Cargo workspace inferred for a file lies above
/// the allowed roots. With no workspaceRoot asked for, the server runs at
/// the allowed root and the row says so; an explicit root outside the
/// allowed roots still fails.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn an_inferred_root_above_the_allowed_roots_falls_back_with_a_warning() {
    let (_dir, root, _) = temp_workspace();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/a\"]\n",
    )
    .expect("workspace");
    let krate = root.join("crates/a");
    std::fs::create_dir_all(krate.join("src")).expect("crate");
    std::fs::write(krate.join("Cargo.toml"), "[package]\nname = \"a\"\n").expect("package");
    let file = krate.join("src/lib.rs");
    std::fs::write(&file, "fn f() {}\n").expect("source");
    let crates = root.join("crates");
    let paths = octocode_runtime_base::test_support::workspace_policy(&crates);
    let execution = user_server(&crates, ".rs", &executable(&crates.join("server")));
    let row = serde_json::json!({
        "operation": "hover", "path": file.to_string_lossy(),
        "symbolName": "absent", "line": 1
    });
    let inferred = run_row(row.clone(), &paths, &execution).await;
    assert_eq!(inferred["errorCode"], "notFound", "{inferred}");
    let warning = inferred["warnings"][0].as_str().unwrap_or_default();
    assert!(
        warning.contains("outside the allowed roots") && warning.contains("runs at ."),
        "{inferred}"
    );

    let mut explicit = row;
    explicit["workspaceRoot"] = serde_json::json!(root.to_string_lossy());
    let refused = run_row(explicit, &paths, &execution).await;
    assert_eq!(refused["errorCode"], "workspaceRootInvalid", "{refused}");
}

/// A fallback names the capability it actually used: the receipt keeps it
/// instead of the operation's own provider, which never answered.
#[test]
fn the_receipt_keeps_the_provider_a_fallback_answered_with() {
    let mut fallback = json_fixture(r#"{"provider": "implementationProvider"}"#)
        .as_object()
        .cloned()
        .expect("object");
    settle_provider(&mut fallback, "subtypes");
    assert_eq!(fallback["provider"], "implementationProvider");
    let mut bare = serde_json::Map::new();
    settle_provider(&mut bare, "subtypes");
    assert_eq!(bare["provider"], "typeHierarchyProvider");
}

/// A configured server that does not start names itself on the row: the
/// command, argv and source the user must fix. With no server discovered
/// there is nothing to name, and the row names nothing.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_server_that_fails_to_start_names_its_invocation() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("a.ts"), "const a = 1;\n").expect("file");
    std::fs::write(root.join("a.unknown"), "a\n").expect("file");
    let command = executable(&root.join("server"));
    let config = root.join("lsp-servers.json");
    std::fs::write(
        &config,
        serde_json::json!({"languageServers": {".ts": {
            "command": command, "args": ["--stdio"], "languageId": "plaintext"
        }}})
        .to_string(),
    )
    .expect("config");
    let execution = super::super::LspExecutionConfig {
        octocode_home: Some(root.to_path_buf()),
        ..super::super::LspExecutionConfig::with_path()
    };
    let hover = |file: &str| {
        serde_json::json!({
            "operation": "hover", "path": root.join(file).to_string_lossy(),
            "symbolName": "a", "line": 1
        })
    };
    // A file with a grammar falls to the syntax rung, which keeps the
    // receipt of the server that did not start and why it did not.
    let failed = run_row(hover("a.ts"), &paths, &execution).await;
    assert_eq!(failed["lsp"]["level"], "syntax", "{failed}");
    assert_eq!(failed["lsp"]["fellBackFrom"]["level"], "server", "{failed}");
    assert_eq!(
        failed["lsp"]["receipt"],
        serde_json::json!({"command": command, "argv": ["--stdio"], "source": "user"}),
        "{failed}"
    );
    let undiscovered = run_row(hover("a.unknown"), &paths, &execution).await;
    assert_eq!(
        undiscovered["errorCode"], "serverUnavailable",
        "{undiscovered}"
    );
    assert_eq!(undiscovered["lsp"]["level"], "text", "{undiscovered}");
    assert!(
        undiscovered["lsp"].get("receipt").is_none(),
        "{undiscovered}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn markdown_without_a_server_offers_supported_source_recovery() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("guide.md"), "# Guide\n").expect("source");
    let row = serde_json::json!({
        "operation": "documentSymbols", "path": root.join("guide.md").to_string_lossy()
    });
    let result = run_row(row, &paths, &super::super::LspExecutionConfig::with_path()).await;
    assert_eq!(result["errorCode"], "serverUnavailable", "{result}");
    let message = result["error"].as_str().expect("error");
    assert!(!message.contains("structureSearch"), "{result}");
    assert!(
        message.contains("inspect the source")
            && !message.contains("localSearch")
            && !message.contains("localFetch"),
        "{result}"
    );
    assert!(message.contains("lsp-servers.json"), "{result}");
    assert_eq!(result["related"][0]["tool"], "localFetch", "{result}");
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn markdown_with_a_custom_server_keeps_the_configured_route() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("guide.md"), "# Guide\n").expect("source");
    let command = executable(&root.join("server"));
    let execution = user_server(&root, ".md", &command);
    let row = serde_json::json!({
        "operation": "hover", "path": root.join("guide.md").to_string_lossy(),
        "symbolName": "absent", "line": 1
    });
    let result = run_row(row, &paths, &execution).await;
    assert_eq!(result["errorCode"], "notFound", "{result}");
    // The configured server would launch: the row is no text-level row.
    assert_ne!(
        result.pointer("/lsp/level"),
        Some(&serde_json::json!("text")),
        "{result}"
    );
}

#[test]
fn workspace_symbols_are_flat_named_and_one_based() {
    let symbol = json_fixture(
        r#"{
            "name": "run",
            "kind": 12,
            "containerName": "",
            "location": {
                "uri": "file:///repo/a.ts",
                "range": {
                    "start": {"line": 9, "character": 2},
                    "end": {"line": 12, "character": 1}
                }
            }
        }"#,
    );
    assert_eq!(
        public_workspace_symbol(&symbol),
        serde_json::json!({
            "symbolName": "run",
            "kind": "function",
            "path": "/repo/a.ts",
            // A SymbolInformation range starts at the declaration, not the
            // name: no column.
            "line": 10,
            "endLine": 13
        })
    );
}

#[test]
fn workspace_symbol_accepts_directory_path() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::create_dir_all(root.join("src")).expect("src");
    let mut q = query(serde_json::json!({
        "operation": "workspaceSymbol", "symbolName": "f",
        "path": root.join("src").to_string_lossy()
    }));
    let resolved = resolve_paths(
        &mut q,
        &paths,
        &octocode_lsp::config::LspDiscoveryOptions::default(),
    )
    .expect("a directory path is the root");
    let src = root.join("src").canonicalize().expect("canonical");
    assert_eq!(resolved, src.to_string_lossy());
    assert_eq!(
        lsp_search_query::workspace_root(&q),
        Some(src.to_string_lossy().as_ref())
    );
    // Other operations still need a file.
    let mut refs = query(serde_json::json!({
        "operation": "references", "symbolName": "f", "line": 1,
        "path": root.join("src").to_string_lossy()
    }));
    assert!(
        resolve_paths(
            &mut refs,
            &paths,
            &octocode_lsp::config::LspDiscoveryOptions::default()
        )
        .is_err()
    );
}

#[test]
fn declared_in_paths_are_workspace_relative() {
    let root = node_at("main", Some("file:///repo/src/deep/a.ts"));
    let mut callee = node_at("map", Some("file:///repo/node_modules/x/index.d.ts"));
    callee["kind"] = serde_json::json!(12);
    let mut outside = node_at("ext", Some("file:///elsewhere/lib.d.ts"));
    outside["kind"] = serde_json::json!(12);
    let edge = |node: serde_json::Value, line: u64| HierarchyEdge {
        node,
        parent: Some(root.clone()),
        level: 1,
        sites: vec![
            serde_json::json!({"start": {"line": line, "character": 2}, "end": {"line": line, "character": 8}}),
        ],
    };
    let items = vec![
        public_edge(Expansion::OutgoingCalls, &edge(callee, 10), None),
        public_edge(Expansion::OutgoingCalls, &edge(outside, 11), None),
    ];
    let mut row = serde_json::json!({"operation": "callees", "matches": items});
    compact_calls(&mut row, &[], &repo_policy());
    let calls = row["files"][0]["matches"].as_array().expect("calls");
    let map_line = name_line("map") + 1;
    let ext_line = name_line("ext") + 1;
    assert_eq!(
        calls,
        &vec![
            serde_json::json!({"symbolName": "map", "kind": "function", "line": map_line,
                "endLine": map_line + 3, "path": "node_modules/x/index.d.ts",
                "sites": [{"line": 11, "column": 3}]}),
            serde_json::json!({"symbolName": "ext", "kind": "function", "line": ext_line,
                "endLine": ext_line + 3, "path": "/elsewhere/lib.d.ts",
                "sites": [{"line": 12, "column": 3}]}),
        ],
        "{row}"
    );
}

/// A hover names its file once, on the row: its `hover` restates no path.
/// The syntax rung answers here (the configured server does not start).
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_hover_restates_no_path_of_its_own_file() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(root.join("a.ts"), "export function greet() { return 1; }\n").expect("file");
    let missing = root.join("missing-server").to_string_lossy().into_owned();
    let row = serde_json::json!({
        "operation": "hover", "path": root.join("a.ts").to_string_lossy(),
        "symbolName": "greet", "line": 1
    });
    let result = run_row(row, &paths, &user_server(&root, ".ts", &missing)).await;
    let hover = result["hover"]
        .as_object()
        .unwrap_or_else(|| panic!("a hover: {result}"));
    assert!(hover.get("path").is_none(), "{result}");
    let lsp = result["lsp"]
        .as_object()
        .unwrap_or_else(|| panic!("a syntax receipt: {result}"));
    assert_eq!(
        lsp.get("level"),
        Some(&serde_json::json!("syntax")),
        "{result}"
    );
    assert!(
        lsp.get("serverAvailable").is_none() && lsp.get("provider").is_none(),
        "{result}"
    );
}

/// Workspace symbols are filed under the file that declares them, as every
/// other lspSearch location is: each file's path once, its rows without it.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn workspace_symbols_are_filed_under_their_files() {
    let (_dir, root, paths) = temp_workspace();
    std::fs::write(
        root.join("a.ts"),
        "export function query() { return 1; }\nexport function queryAll() { return 2; }\n",
    )
    .expect("a");
    std::fs::write(
        root.join("b.ts"),
        "export function query() { return 3; }\nexport function queryOne() { return 4; }\n",
    )
    .expect("b");
    let missing = root.join("missing-server").to_string_lossy().into_owned();
    let row = serde_json::json!({
        "operation": "workspaceSymbol", "path": root.to_string_lossy(),
        "symbolName": "query"
    });
    let result = run_row(row, &paths, &user_server(&root, ".ts", &missing)).await;
    assert!(result.get("matches").is_none(), "{result}");
    let files = result["files"]
        .as_array()
        .unwrap_or_else(|| panic!("files: {result}"));
    let mut seen = std::collections::BTreeSet::new();
    let mut rows = 0;
    for file in files {
        let path = file["path"].as_str().expect("path");
        assert!(seen.insert(path.to_owned()), "each file once: {result}");
        for found in file["matches"].as_array().expect("matches") {
            assert!(found.get("path").is_none(), "{result}");
            assert!(
                found["symbolName"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("query")),
                "{result}"
            );
            rows += 1;
        }
    }
    assert!(rows >= 3 && seen.len() >= 2, "{result}");
}

/// Declaration kinds speak the vocabulary localSearch and structureSearch name the
/// same declaration with (the syntax declaration kinds structureSearch's
/// symbolKinds takes): a type alias is `type`, a trait `trait`, a data
/// member `property`.
#[test]
fn lsp_kinds_name_declarations_as_the_syntax_tools_do() {
    use crate::lsp_search::render::symbol_kind_name;
    for (kind, named) in [
        (json!("type"), "type"),
        (json!("trait"), "trait"),
        (json!("union"), "struct"),
        (json!(octocode_engine::symbol_kind::FIELD), "property"),
        (json!(octocode_engine::symbol_kind::PROPERTY), "property"),
        (json!(octocode_engine::symbol_kind::STRUCT), "struct"),
    ] {
        let name = symbol_kind_name(Some(&kind));
        assert_eq!(name, named, "{kind}");
        assert!(
            octocode_syntax::signatures::DECLARATION_KINDS.contains(&name.as_str()),
            "{kind} -> {name}"
        );
    }
}
