use super::{Cause, WarmState, anchor_file, lead_file};
use octocode_test_support::json_fixture;
use serde_json::json;

/// A state whose session already called lspSearch.
fn opened() -> WarmState {
    let mut state = WarmState::default();
    state.open();
    state
}

#[test]
fn completed_prewarms_do_not_exhaust_future_workspaces() {
    let mut state = opened();
    for i in 0..3 {
        let key = format!("workspace-{i}");
        assert!(state.begin(&key, Cause::Lead));
        state.finish(&key, true);
    }
    assert!(state.begin("workspace-3", Cause::Lead));
    assert!(!state.begin("workspace-3", Cause::Lead));
}

#[test]
fn a_previously_warm_server_can_be_warmed_again_after_cooldown() {
    let mut state = opened();
    assert!(state.begin("workspace", Cause::Lead));
    state.finish("workspace", true);
    assert!(!state.begin("workspace", Cause::Lead));
    state.recent.front_mut().unwrap().1 =
        std::time::Instant::now() - super::PREWARM_COOLDOWN - std::time::Duration::from_secs(1);
    assert!(state.begin("workspace", Cause::Lead));
}

/// A session that has not called lspSearch starts no server for a lead (a
/// hit, a read, a manifest, a served lspSearch call); its first lspSearch
/// opens prewarm.
#[test]
fn a_lead_starts_nothing_before_the_sessions_first_lsp_search() {
    let mut state = WarmState::default();
    assert!(!state.begin("ts", Cause::Lead));
    assert_eq!(state.admitted(), 0);
    state.open();
    assert!(state.begin("ts", Cause::Lead));
    assert_eq!(state.admitted(), 1);
}

/// The background start an lspSearch makes for its own server (after a saved
/// answer) is the call asking: it passes a waiting gate and opens it.
#[test]
fn an_lsp_search_start_opens_prewarm() {
    let mut state = WarmState::default();
    assert!(state.begin("ts", Cause::Asked));
    assert!(state.begin("py", Cause::Lead));
    assert_eq!(state.admitted(), 2);
}

/// A runtime that ends with its call starts nothing in the background, for a
/// lead or for an lspSearch, and an lspSearch does not reopen it; `all`
/// opens prewarm from the start.
#[test]
fn a_one_call_runtime_starts_nothing_and_all_starts_open() {
    let mut state = WarmState::default();
    state.close();
    state.open();
    assert!(!state.begin("ts", Cause::Lead));
    assert!(!state.begin("ts", Cause::Asked));
    assert_eq!(state.admitted(), 0);
    let mut eager = WarmState::eager();
    assert!(eager.begin("ts", Cause::Lead));
    eager.close();
    assert!(!eager.begin("py", Cause::Lead));
    assert_eq!(eager.admitted(), 1);
}

/// A policy whose workspace is `dir`.
fn workspace_paths(dir: &std::path::Path) -> octocode_runtime_base::policy::path::PathPolicy {
    octocode_runtime_base::policy::path::PathPolicy::new(
        octocode_runtime_base::policy::path::PathPolicyConfig {
            workspace_root: Some(dir.to_path_buf()),
            ..octocode_runtime_base::policy::path::PathPolicyConfig::default()
        },
    )
    .expect("path policy")
}

/// The top hit names the file, else a file query path. A local tool states
/// hits workspace-relative, so a relative path resolves against the
/// workspace, as the call itself would.
#[test]
fn anchor_prefers_the_top_hit_then_a_file_query_path() {
    let dir_dir = octocode_runtime_base::test_support::Fixture::new();
    let dir = dir_dir.0.clone();
    std::fs::create_dir_all(&dir).expect("dir");
    let paths = workspace_paths(&dir);
    let hit = dir.join("hit.ts");
    let read = dir.join("read.ts");
    std::fs::write(&hit, "export const a = 1;\n").expect("hit");
    std::fs::write(&read, "export const b = 1;\n").expect("read");
    let search = json!({"path": dir});
    let data = json!({"files": [{"path": hit}, {"path": read}]});
    assert_eq!(anchor_file(&paths, &search, &data), Some(hit.clone()));
    assert_eq!(
        anchor_file(&paths, &json!({"path": read}), &json!({})),
        Some(read.clone())
    );
    assert_eq!(
        anchor_file(
            &paths,
            &search,
            &json_fixture(r#"{"files": [{"path": "hit.ts"}]}"#)
        ),
        Some(hit.clone()),
        "a workspace-relative hit resolves"
    );
    assert_eq!(
        anchor_file(&paths, &json_fixture(r#"{"path": "read.ts"}"#), &json!({})),
        Some(read),
        "a workspace-relative read resolves"
    );
    // A directory query with no hits, or a path to no file, names no file.
    assert_eq!(
        anchor_file(&paths, &search, &json_fixture(r#"{"files": []}"#)),
        None
    );
    assert_eq!(
        anchor_file(
            &paths,
            &search,
            &json_fixture(r#"{"files": [{"path": "gone.ts"}]}"#)
        ),
        None
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The settled response is the input: a served lead (absolute, a file
/// uri, or workspace-relative as the stage leaves it) resolves; a lead the
/// stage stripped, another tool's call, a row that did not answer and
/// provider-embedded data name no file.
#[test]
fn a_served_lsp_lead_points_at_its_anchor_file() {
    let fixture = octocode_runtime_base::test_support::Fixture::new();
    let dir = fixture.0.clone();
    std::fs::create_dir_all(&dir).expect("dir");
    let file = dir.join("a.ts");
    std::fs::write(&file, "export const a = 1;\n").expect("file");
    let paths = workspace_paths(&dir);
    let tool = octocode_runtime_base::id::ToolId::LocalSearch;
    let served = |input: serde_json::Value, row: serde_json::Value| {
        let mut row = row;
        row["data"]["related"] = json!([{"tool": "lspSearch", "kind": "related", "input": input}]);
        json!({"results": [row]})
    };
    let query = |path: String| json!({"queries": [{"path": path, "symbolName": "a", "line": 1}]});
    let row = || json_fixture(r#"{"index": 0, "data": {"files": [{"path": "a.ts"}]}}"#);
    let uri = format!("file://{}", file.display());
    assert_eq!(
        lead_file(&paths, tool, &served(query(uri), row())),
        Some(file.clone())
    );
    assert_eq!(
        lead_file(
            &paths,
            tool,
            &served(query(file.display().to_string()), row())
        ),
        Some(file.clone())
    );
    assert_eq!(
        lead_file(&paths, tool, &served(query("a.ts".into()), row())),
        Some(file.clone()),
        "a workspace-relative served lead resolves"
    );
    let encoded = dir.join("a b.ts");
    std::fs::write(&encoded, "export const b = 1;\n").expect("spaced file");
    let uri = format!("file://{}/a%20b.ts", dir.display());
    assert_eq!(
        lead_file(&paths, tool, &served(query(uri), row())),
        Some(encoded)
    );
    // The stage stripped the lead: no cause, no server.
    assert_eq!(lead_file(&paths, tool, &json!({"results": [row()]})), None);
    let other = json_fixture(
        r#"{
                "results": [
                    {
                        "index": 0,
                        "data": {
                            "related": [
                                {
                                    "tool": "localFetch",
                                    "kind": "related",
                                    "input": {"queries": [{"path": "a.ts"}]}
                                }
                            ]
                        }
                    }
                ]
            }"#,
    );
    assert_eq!(lead_file(&paths, tool, &other), None);
    let empty = json_fixture(r#"{"index": 0, "status": "empty", "data": {}}"#);
    assert_eq!(
        lead_file(&paths, tool, &served(query("a.ts".into()), empty)),
        None
    );
    let provider = json!({"results": [{"index": 0, "data": {"files": [{"path": "a.ts",
            "provider": {"tool": "lspSearch", "kind": "related", "input": query("a.ts".into())}}]}}]});
    assert_eq!(lead_file(&paths, tool, &provider), None);
    let _ = std::fs::remove_dir_all(dir);
}
