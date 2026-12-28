//! Receipts from a real child server: a capability the server does not
//! advertise lists the operations it does, and the opt-in trace names the
//! server's state without a path.

use super::*;

/// The fixture advertises only `hoverProvider`: `callers` fails as
/// `capabilityUnavailable`, and the row lists the operations to retry with.
#[test]
fn a_missing_capability_lists_the_operations_the_server_advertises() {
    if !require_node() {
        return;
    }
    let (_dir, root, script) = fixture();
    // A callable anchor: a literal constant is answered `notCallable` before
    // any server is asked.
    std::fs::write(root.join("a.ts"), "const a = () => 1;\n").expect("source");
    let config = root.join("lsp-servers.json");
    std::fs::write(
        &config,
        serde_json::json!({"languageServers": {".ts": {
            "command": script.to_string_lossy(), "args": [], "languageId": "plaintext"
        }}})
        .to_string(),
    )
    .expect("config");
    let execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(root.to_path_buf()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    };
    let query: LspSearchQuery = serde_json::from_value(serde_json::json!({
        "operation": "callers", "path": root.join("a.ts").to_string_lossy(),
        "symbolName": "a", "line": 1
    }))
    .expect("query");
    let pool = fake_server_pool();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let row = runtime
        .block_on(crate::lsp_search::execute(
            query,
            &octocode_runtime_base::execution::cancel::NeverCancel,
            &pool,
            &paths,
            &execution,
            None,
            crate::lsp_search::test_answers(),
        ))
        .expect("capability row");
    assert_row_contract(ToolId::LspSearch, &row);
    // A file with a tree-sitter grammar degrades to the syntax rung on
    // capabilityUnavailable while preserving the server's advertised operations
    // in `lsp.receipt`.
    assert_eq!(row["lsp"]["level"], "syntax", "{row}");
    assert_eq!(row["isPartial"], true, "{row}");
    assert_eq!(
        row["lsp"]["receipt"],
        serde_json::json!({
            "command": script.to_string_lossy(), "source": "user",
            "operations": ["hover", "diagnostic"]
        }),
        "{row}"
    );
    assert!(
        row["lsp"]["fellBackFrom"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("callHierarchyProvider")),
        "{row}"
    );
    runtime.block_on(pool.clear_all());
}
