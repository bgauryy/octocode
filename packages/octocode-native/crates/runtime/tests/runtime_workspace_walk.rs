//! Cross-tool `Watch`-proven directory walk sharing (`workspace_walk`):
//! `structureSearch` (`files` & `tree`), `localSearch`, `astSearch` (`match`
//! & `symbols`), and `lspSearch` (`locateSymbol`) share a single physical OS
//! directory walk over a settled workspace in both directions and invalidate
//! immediately when the tree or `.gitignore` changes.

use crate::support::{Run as _, Workspace};
use octocode_tools_shared::workspace_walk::physical_walks_under;
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn all_four_local_tools_share_one_physical_walk_and_invalidate_on_fs_change() {
    let workspace = Workspace::new();
    workspace.write(".git/HEAD", "ref: refs/heads/main\n");
    workspace.write("src/lib.rs", "pub fn shared_target() -> usize { 42 }\n");
    workspace.write(
        "src/helper.ts",
        "export function sharedHelper(): number { return 7; }\n",
    );
    workspace.write("node_modules/pkg/index.js", "module.exports = {};\n");
    workspace.write(".gitignore", "*.tmp\nnode_modules/\n");
    workspace.write("src/ignored.tmp", "pub fn shared_target() {}\n");
    std::fs::write(
        workspace.home.join("lsp-servers.json"),
        json!({
            "languageServers": {
                ".rs": {
                    "command": "nonexistent-octocode-test-lsp",
                    "args": [],
                    "languageId": "rust"
                }
            }
        })
        .to_string(),
    )
    .expect("lsp-servers.json");

    tokio::time::sleep(Duration::from_millis(40)).await;
    octocode_engine::stamp::settle_written_so_far();

    let runtime = workspace.runtime(&[]);
    let root = &workspace.workspace;
    let before = physical_walks_under(root);

    // 1. `structureSearch` (`files`, whole-scope sort) collects `Proven<WalkSnapshot>` once.
    let s_sorted = runtime
        .run(
            "ws-1".into(),
            "structureSearch".into(),
            json!({ "queries": [{ "operation": "files", "path": ".", "sort": { "by": "path", "order": "asc" } }] }),
        )
        .await
        .expect("structureSearch sorted files")
        .structured_content
        .into_value();
    assert!(
        s_sorted["results"][0]["data"]["files"].is_array(),
        "{s_sorted}"
    );
    assert_eq!(physical_walks_under(root) - before, 1);

    // 2. Default `structureSearch` (`files` traversal & `tree`) replay the snapshot with zero walks.
    let s_files = runtime
        .run(
            "ws-2".into(),
            "structureSearch".into(),
            json!({ "queries": [{ "operation": "files", "path": "." }] }),
        )
        .await
        .expect("structureSearch default files")
        .structured_content
        .into_value();
    assert!(
        s_files["results"][0]["data"]["files"].is_array(),
        "{s_files}"
    );
    assert_eq!(physical_walks_under(root) - before, 1);

    let s_tree = runtime
        .run(
            "ws-3".into(),
            "structureSearch".into(),
            json!({ "queries": [{ "operation": "tree", "path": "." }] }),
        )
        .await
        .expect("structureSearch tree")
        .structured_content
        .into_value();
    assert!(s_tree["results"][0]["data"]["files"].is_array(), "{s_tree}");
    assert_eq!(physical_walks_under(root) - before, 1);

    // 3. `localSearch` replays the same snapshot with zero new walks.
    let l_res = runtime
        .run(
            "ws-4".into(),
            "localSearch".into(),
            json!({ "queries": [{ "path": ".", "matchString": ["shared_target"] }] }),
        )
        .await
        .expect("localSearch")
        .structured_content
        .into_value();
    assert_eq!(
        l_res["results"][0]["data"]["files"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "{l_res}"
    );
    assert_eq!(physical_walks_under(root) - before, 1);

    // 4. `astSearch` (`match` + `symbols`) replays the same snapshot with zero new walks.
    let a_match = runtime
        .run(
            "ws-5".into(),
            "astSearch".into(),
            json!({ "queries": [{ "operation": "match", "path": ".", "rule": { "pattern": "pub fn $NAME() -> usize { $$$ }" } }] }),
        )
        .await
        .expect("astSearch match")
        .structured_content
        .into_value();
    assert_eq!(
        a_match["results"][0]["data"]["files"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "{a_match}"
    );
    assert_eq!(physical_walks_under(root) - before, 1);

    let a_symbols = runtime
        .run(
            "ws-6".into(),
            "astSearch".into(),
            json!({ "queries": [{ "operation": "symbols", "path": ".", "symbolFilter": { "terms": ["sharedHelper"] } }] }),
        )
        .await
        .expect("astSearch symbols")
        .structured_content
        .into_value();
    assert_eq!(
        a_symbols["results"][0]["data"]["files"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "{a_symbols}"
    );
    assert_eq!(physical_walks_under(root) - before, 1);

    // 5. `lspSearch` (`references` text fallback) replays the same snapshot with zero new walks.
    let lsp_res = runtime
        .run(
            "ws-7".into(),
            "lspSearch".into(),
            json!({ "queries": [{ "operation": "references", "path": "src/lib.rs", "symbolName": "shared_target", "line": 1 }] }),
        )
        .await
        .expect("lspSearch references")
        .structured_content
        .into_value();
    assert!(lsp_res["results"][0]["data"].is_object(), "{lsp_res}");
    assert_eq!(
        physical_walks_under(root) - before,
        1,
        "all 4 tools must execute 1 physical walk total on a settled workspace"
    );

    // 6. Creating a new file invalidates the Watch proof; `localSearch` walks once,
    // and subsequent default `structureSearch` replays that new snapshot with zero walks.
    workspace.write(
        "src/added.rs",
        "pub fn brand_new_symbol() -> usize { 99 }\n",
    );
    tokio::time::sleep(Duration::from_millis(40)).await;
    octocode_engine::stamp::settle_written_so_far();

    let after_add = runtime
        .run(
            "ws-8".into(),
            "localSearch".into(),
            json!({ "queries": [{ "path": ".", "matchString": ["brand_new_symbol"] }] }),
        )
        .await
        .expect("localSearch after add")
        .structured_content
        .into_value();
    assert_eq!(
        after_add["results"][0]["data"]["files"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "{after_add}"
    );
    assert_eq!(physical_walks_under(root) - before, 2);

    let s_after = runtime
        .run(
            "ws-9".into(),
            "structureSearch".into(),
            json!({ "queries": [{ "operation": "files", "path": ".", "include": ["added.rs"] }] }),
        )
        .await
        .expect("structureSearch after add")
        .structured_content
        .into_value();
    assert!(
        s_after["results"][0]["data"]["files"]
            .as_array()
            .is_some_and(|f| !f.is_empty()),
        "{s_after}"
    );
    assert_eq!(physical_walks_under(root) - before, 2);
    runtime.close().await;
}

#[tokio::test]
async fn local_index_store_persists_source_free_shards_and_preserves_masked_counts_on_cold_run() {
    let workspace = Workspace::new();
    workspace.write(
        "src/clean.rs",
        "pub fn unique_clean_marker_alpha() -> usize { 1 }\n",
    );
    workspace.write(
        "src/with_token.rs",
        "const FAKE: &str = \"ghp_1234567890abcdefghijklmnopqrstuvwxyzABCD\";\npub fn other_fn() {}\n",
    );
    tokio::time::sleep(Duration::from_millis(40)).await;
    octocode_engine::stamp::settle_written_so_far();

    let runtime1 = workspace.runtime(&[]);
    let warm = runtime1
        .run(
            "idx-1".into(),
            "localSearch".into(),
            json!({ "queries": [{ "path": ".", "matchString": ["unique_clean_marker_alpha"] }] }),
        )
        .await
        .expect("warm localSearch")
        .structured_content
        .into_value();
    assert_eq!(
        warm["results"][0]["data"]["files"].as_array().map(Vec::len),
        Some(1),
        "{warm}"
    );
    let warm_redactions = warm["results"][0]["data"]["summary"]["redactions"].clone();
    runtime1.close().await;

    // Inspect persisted shards under cache/local-index-v2: must exist and contain zero source text or tokens.
    let index_dir = workspace.home.join("cache").join("local-index-v2");
    assert!(
        index_dir.is_dir(),
        "local-index-v2 directory should be written"
    );
    let mut shard_count = 0usize;
    for ws_entry in std::fs::read_dir(&index_dir).expect("workspaces") {
        let ws_dir = ws_entry.expect("workspace dir").path();
        if ws_dir.is_dir() {
            for file in std::fs::read_dir(&ws_dir).expect("pack shards") {
                let path = file.expect("pack shard").path();
                if path.extension().and_then(|e| e.to_str()) != Some("pack") {
                    continue;
                }
                let bytes = std::fs::read(&path).expect("read pack shard");
                shard_count += 1;
                let lossy = String::from_utf8_lossy(&bytes);
                assert!(
                    !lossy.contains("unique_clean_marker_alpha")
                        && !lossy.contains("ghp_1234567890"),
                    "persisted trigram pack shard must never contain raw source or secret tokens"
                );
            }
        }
    }
    assert!(
        shard_count >= 1,
        "at least one subtree pack shard persisted"
    );

    // Simulate cold start for this workspace's files without mutating sibling tests' caches.
    let canonical_root = workspace
        .workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.workspace.clone());
    for rel in ["src/clean.rs", "src/with_token.rs"] {
        octocode_engine::search::trigram_index::evict_path(&workspace.workspace.join(rel));
        octocode_engine::search::trigram_index::evict_path(&canonical_root.join(rel));
    }
    let runtime2 = workspace.runtime(&[]);
    let cold = runtime2
        .run(
            "idx-2".into(),
            "localSearch".into(),
            json!({ "queries": [{ "path": ".", "matchString": ["unique_clean_marker_alpha"] }] }),
        )
        .await
        .expect("cold localSearch")
        .structured_content
        .into_value();
    assert_eq!(
        cold["results"][0]["data"]["files"].as_array().map(Vec::len),
        Some(1),
        "{cold}"
    );
    assert_eq!(
        cold["results"][0]["data"]["summary"]["redactions"], warm_redactions,
        "cold trigram skip must preserve exact masked/redaction summary"
    );
    runtime2.close().await;
}
