//! V1 regression tests: custom `lsp-servers.json` bypasses IDE, dirty IDE
//! buffer fails over with `fellBackFrom: ide`, `includeDeclaration: false`
//! filtering and ranked `workspaceSymbol` in IDE responses, and
//! `OCTOCODE_LSP_ROUTER=legacy` opt-out.
use super::{Bridge, Editor, location, result};
use octocode_test_support::json_fixture;
use serde_json::json;

/// V1: A custom `lsp-servers.json` server bypasses the IDE bridge under
/// adaptive routing; `OCTOCODE_LSP_ROUTER=legacy` still calls the IDE first.
#[tokio::test(flavor = "current_thread")]
async fn custom_server_bypasses_ide_in_adaptive_mode_and_uses_ide_in_legacy_mode() {
    let editor = Editor::with_file("a.ts");
    editor.without_server_for(".ts");
    let uri = editor.uri();
    let bridge = Bridge::serve(Box::new(move |_| {
        result(json!([location(&uri, 0, 16, 22)]))
    }));
    editor.open(&bridge);

    let adaptive = editor
        .ask(json_fixture(
            r#"{"operation": "definition", "symbolName": "target", "line": 1}"#,
        ))
        .await;
    assert_ne!(adaptive["lsp"]["level"], "ide", "{adaptive}");
    assert!(
        bridge.methods().is_empty(),
        "custom server must bypass IDE in adaptive mode: {:?}",
        bridge.methods()
    );

    // Explicit opt-out: OCTOCODE_LSP_ROUTER=legacy restores IDE-first.
    let paths = octocode_runtime_base::test_support::workspace_policy(&editor.root);
    let pool = crate::lsp_search::tests::fake_server_pool();
    let mut execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(editor.home.clone()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    };
    execution
        .env
        .insert("OCTOCODE_LSP_ROUTER".to_owned(), "legacy".to_owned());
    let query: octocode_contract_types::LspSearchQuery = serde_json::from_value(json!({
        "operation": "definition",
        "path": editor.file.to_string_lossy(),
        "symbolName": "target",
        "line": 1
    }))
    .expect("query");
    let legacy = crate::lsp_search::execute(
        query,
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &pool,
        &paths,
        &execution,
        None,
        crate::lsp_search::test_answers(),
    )
    .await
    .expect("legacy row");
    assert_eq!(legacy["lsp"]["level"], "ide", "{legacy}");
    assert_eq!(bridge.methods(), vec!["definition"]);
}

/// V1: When the IDE bridge reports `dirty: true` (unsaved buffer), the request
/// fails over cleanly with `fellBackFrom.level == "ide"` (or warning on syntax
/// fallback) instead of returning stale unsaved IDE positions.
#[tokio::test(flavor = "current_thread")]
async fn dirty_ide_buffer_fails_over_cleanly() {
    let editor = Editor::with_file("notes.zzz");
    let bridge = Bridge::serve(Box::new(|_| (200, json!({"result": [], "dirty": true}))));
    editor.open(&bridge);
    let row = editor
        .ask(json_fixture(r#"{"operation": "documentSymbols"}"#))
        .await;
    assert_ne!(row["lsp"]["level"], "ide", "{row}");
    assert_eq!(row["lsp"]["fellBackFrom"]["level"], "ide", "{row}");
    let reason = row["lsp"]["fellBackFrom"]["reason"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reason.contains("unsaved"),
        "expected dirty reason: {reason}"
    );
}

/// V1: IDE `references` honors `includeDeclaration: false`, and IDE
/// `workspaceSymbol` ranks exact workspace matches ahead of fuzzy/build matches.
#[tokio::test(flavor = "current_thread")]
async fn ide_references_filters_declaration_and_workspace_symbol_ranks_exact_first() {
    let editor = Editor::new();
    let uri = editor.uri();
    let dist_dir = editor.root.join("dist");
    std::fs::create_dir_all(&dist_dir).expect("dist");
    let dist_file = dist_dir.join("bundle.ts");
    std::fs::write(&dist_file, "export function target() {}\n").expect("dist file");
    let dist_uri = octocode_lsp::uri::path_to_uri(&dist_file.to_string_lossy()).expect("uri");
    let uri_for_bridge = uri.clone();
    let bridge = Bridge::serve(Box::new(move |body| match body["method"].as_str() {
        Some("references") => result(json!([
            location(&uri_for_bridge, 0, 16, 22),
            location(&uri_for_bridge, 1, 29, 35)
        ])),
        Some("workspaceSymbol") => result(json!([
            {"name": "my_target_helper", "kind": 12, "location": location(&uri_for_bridge, 0, 16, 22)},
            {"name": "target", "kind": 12, "location": location(&dist_uri, 0, 16, 22)},
            {"name": "target", "kind": 12, "location": location(&uri_for_bridge, 0, 16, 22)}
        ])),
        _ => (404, json!({"error": "unknown", "reason": "method"})),
    }));
    editor.open(&bridge);

    let refs = editor
        .ask(json_fixture(
            r#"{
                "operation": "references",
                "symbolName": "target",
                "line": 1,
                "includeDeclaration": false
            }"#,
        ))
        .await;
    assert_eq!(refs["lsp"]["level"], "ide", "{refs}");
    let text = refs.to_string();
    assert!(text.contains("target();"), "call site kept: {refs}");
    assert!(
        !text.contains("\"role\":\"declaration\""),
        "declaration filtered when includeDeclaration=false: {refs}"
    );

    let ws = editor
        .ask(json_fixture(
            r#"{"operation": "workspaceSymbol", "symbolName": "target"}"#,
        ))
        .await;
    assert_eq!(ws["lsp"]["level"], "ide", "{ws}");
    let files = ws["files"].as_array().expect("workspace symbol files");
    assert_eq!(files.len(), 2, "{ws}");
    let first_path = files[0]["path"].as_str().unwrap_or_default();
    let first_name = files[0]["matches"][0]["symbolName"]
        .as_str()
        .unwrap_or_default();
    assert!(
        !first_path.contains("dist"),
        "source match ranked ahead of dist build output: {ws}"
    );
    assert_eq!(
        first_name, "target",
        "exact match ranked ahead of fuzzy match: {ws}"
    );
}
