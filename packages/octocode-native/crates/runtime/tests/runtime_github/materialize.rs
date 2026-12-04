//! Tree materialization and the opt-in MCP clone tool through the runtime.

use crate::support::{self, Run as _};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use octocode_test_support::json_fixture;
use serde_json::json;
use support::{Workspace, call, row_data, row_status};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn github_tree_materialize_is_accepted_and_emits_location() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"default_branch": "main"}"#)),
        )
        .mount(&server)
        .await;
    let entries = json!(
        (0..60)
            .map(|n| json!({"name":format!("f{n:02}.rs"),"path":format!("f{n:02}.rs"),"type":"file","size":9,"sha":"1".repeat(40)}))
            .collect::<Vec<_>>()
    );
    octocode_test_support::mock_http::mount_folder_tree(
        &server,
        "/api/v3/repos/a/b",
        sha,
        "",
        &entries,
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents"))
        .and(query_param("ref", sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(entries))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("/api/v3/repos/a/b/commits/(main|HEAD)$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha": sha})))
        .mount(&server)
        .await;
    for name in (0..60).map(|n| format!("f{n:02}.rs")) {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/contents/{name}")))
            .and(query_param("ref", sha))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type": "file",
                "encoding": "base64",
                "content": STANDARD.encode("fn x(){}\n"),
                "size": 8,
                "sha": "a".repeat(40),
                "path": name
            })))
            .mount(&server)
            .await;
    }

    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let outcome = call(
        &runtime,
        "ghStructure",
        json_fixture(
            r#"{
                "operation": "tree",
                "owner": "a",
                "repo": "b",
                "materialize": true
            }"#,
        ),
    )
    .await
    .expect("tree materialize");
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    let data = row_data(&outcome);
    assert!(data["location"]["path"].as_str().is_some(), "{}", data);
    assert_eq!(data["location"]["coverage"]["state"], "complete", "{data}");
    assert!(
        data.pointer("/next/continueMaterialize").is_none(),
        "{data}"
    );
    let local = std::path::PathBuf::from(data["location"]["path"].as_str().expect("checkout"));
    for name in (0..60).map(|n| format!("f{n:02}.rs")) {
        assert_eq!(
            std::fs::read_to_string(local.join(name)).expect("materialized source"),
            "fn x(){}\n"
        );
    }
    runtime.close().await;
}

/// A materialize the caller bounds with `maxDepth` lists folders below it
/// without writing them: not complete, and `next.expandDepth` writes them.
#[tokio::test]
async fn github_tree_materialize_with_unwritten_folders_is_not_complete() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"default_branch": "main"}"#)),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents"))
        .and(query_param("ref", sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name":"one.rs","path":"one.rs","type":"file","size":4,"sha":"1".repeat(40)},
            {"name":"router","path":"router","type":"dir","sha":"2".repeat(40)}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("/api/v3/repos/a/b/commits/(main|HEAD)$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha": sha})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/one.rs"))
        .and(query_param("ref", sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file", "encoding": "base64", "content": STANDARD.encode("fn x(){}\n"),
            "size": 8, "sha": "a".repeat(40), "path": "one.rs"
        })))
        .mount(&server)
        .await;
    // GitHub answers the commit's recursive tree on the first call, as it
    // does for any commit that exists: a continuation replays the answers
    // the call that issued it saw (a not-found among them), so the
    // expansion reads this same tree without asking again.
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/a/b/git/trees/{sha}")))
        .and(query_param("recursive", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"sha":sha,"truncated":false,"tree":[
                {"path":"one.rs","type":"blob","mode":"100644","sha":"a".repeat(40)},
                {"path":"router","type":"tree","mode":"040000","sha":"b".repeat(40)},
                {"path":"router/inside.rs","type":"blob","mode":"100644","sha":"c".repeat(40)}
            ]}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let outcome = call(
        &runtime,
        "ghStructure",
        json_fixture(
            r#"{
                "operation": "tree",
                "owner": "a",
                "repo": "b",
                "materialize": true,
                "maxDepth": 1
            }"#,
        ),
    )
    .await
    .expect("tree materialize");
    let data = row_data(&outcome);
    // A partial page states it once: partialReasons or a floor countScope, no
    // isPartial and no `location.coverage` beside them.
    assert!(data["location"].get("coverage").is_none(), "{data}");
    assert!(data.get("isPartial").is_none(), "{data}");
    assert!(
        !data["partialReasons"].is_null()
            || data["pagination"]["countScope"]
                .as_str()
                .is_some_and(|scope| scope != "complete"),
        "{data}"
    );
    assert!(
        data["partialReasons"]
            .as_array()
            .is_some_and(|reasons| reasons.contains(&json!("materializeDepth"))),
        "{data}"
    );
    let deeper = &data["next"]["expandDepth"];
    assert_eq!(deeper["tool"], "ghStructure", "{data}");
    assert!(deeper["input"]["cursor"].is_string(), "{data}");
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/router%2Finside.rs"))
        .and(query_param("ref",sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"type":"file","encoding":"base64","content":STANDARD.encode("fn inside() {}\n"),"size":15,"sha":"c".repeat(40),"path":"router/inside.rs"})))
        .expect(1).mount(&server).await;
    let expanded = call(&runtime, "ghStructure", deeper["input"].clone())
        .await
        .expect("issued depth expansion");
    let completed = row_data(&expanded);
    assert_eq!(
        completed["location"]["coverage"]["state"], "complete",
        "{completed}"
    );
    let local = std::path::Path::new(completed["location"]["path"].as_str().expect("checkout"));
    assert_eq!(
        std::fs::read_to_string(local.join("router/inside.rs")).expect("nested source"),
        "fn inside() {}\n"
    );
    runtime.close().await;
}

#[tokio::test]
async fn clone_is_unavailable_under_memory_storage_on_every_surface() {
    let server = MockServer::start().await;
    for surface in [
        octocode_runtime_base::config::RuntimeSurface::Cli,
        octocode_runtime_base::config::RuntimeSurface::Mcp,
    ] {
        for enabled in ["false", "true"] {
            let workspace = Workspace::new();
            let mut input = workspace.config(&[
                ("OCTOCODE_ENABLE_CLONE", enabled.into()),
                ("OCTOCODE_STORAGE_MODE", "memory".into()),
                ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
            ]);
            input.runtime_surface = surface;
            let runtime = octocode_native::runtime::ToolRuntime::with_limits(
                input,
                crate::support::FIXTURE_LIMITS,
            )
            .expect("runtime");
            assert!(!runtime.is_available("ghCloneRepo"));
            let result = runtime
                .run_mcp(
                    "mcp-clone".into(),
                    "ghCloneRepo".into(),
                    json_fixture(r#"{"queries": [{"owner": "a", "repo": "b"}]}"#),
                )
                .await
                .expect("MCP response");
            assert_eq!(
                crate::support::mcp_payload(&result)["errorCode"],
                "toolUnavailable",
                "{result}"
            );
            assert!(
                result.to_string().contains("OCTOCODE_STORAGE_MODE"),
                "{result}"
            );
            runtime.close().await;
        }
    }
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "storage prerequisite precedes GitHub work"
    );
}

/// Materialize writes a tree for the local tools to read: an MCP server
/// with them off lists ghStructure without it, and a client that sends it
/// anyway is refused by name before any GitHub work, with nothing written.
#[tokio::test]
async fn materialize_without_local_tools_is_refused_before_any_github_work() {
    let server = MockServer::start().await;
    let workspace = Workspace::new();
    let mut input = workspace.config(&[
        ("OCTOCODE_ENABLE_LOCAL", "false".into()),
        ("OCTOCODE_STORAGE_MODE", "persistent".into()),
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
    ]);
    input.runtime_surface = octocode_runtime_base::config::RuntimeSurface::Mcp;
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(input, crate::support::FIXTURE_LIMITS)
            .expect("runtime");
    assert!(!runtime.is_available("localFetch"));
    assert!(runtime.is_available("ghStructure"));
    let result = runtime
        .run_mcp(
            "mcp-materialize".into(),
            "ghStructure".into(),
            json!({"queries": [{"operation": "tree", "owner": "a", "repo": "b", "materialize": true}]}),
        )
        .await
        .expect("MCP response");
    let text = result.to_string();
    assert!(text.contains("materialize requires local tools"), "{text}");
    assert!(text.contains("OCTOCODE_ENABLE_LOCAL"), "{text}");
    // A setting is the whole repair: an example of the same call would only
    // be refused again.
    assert!(!text.contains("Example:"), "{text}");
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "the local prerequisite precedes GitHub work"
    );
    assert!(
        !workspace.home.join("tmp/materialize").exists(),
        "a server without local tools wrote a checkout"
    );
    runtime.close().await;
}

/// Memory mode disables materialization (docs/STORAGE_AND_LIMITS.md), as it does
/// clone: a materialize row is refused by name before any GitHub work, writes
/// nothing, and a plain listing and any other row of the batch still answer.
#[tokio::test]
async fn memory_storage_refuses_materialize_before_any_github_work() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents"))
        .and(query_param("ref", sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name":"one.rs","path":"one.rs","type":"file","size":4,"sha":"1".repeat(40)}
        ])))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("OCTOCODE_STORAGE_MODE", "memory".into()),
    ]);
    let refused = call(
        &runtime,
        "ghStructure",
        json!({"operation":"tree","owner":"a","repo":"b","ref":sha,"materialize":true}),
    )
    .await
    .expect("row");
    assert_eq!(
        row_status(&refused),
        "error",
        "{}",
        refused.structured_content
    );
    let row = row_data(&refused);
    assert_eq!(row["errorCode"], "persistentStorageDisabled", "{row}");
    assert!(row.to_string().contains("materialize"), "{row}");
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "the storage prerequisite precedes GitHub work"
    );
    assert!(
        !workspace.home.join("tmp/materialize").exists(),
        "memory mode wrote a checkout"
    );
    let listed = call(
        &runtime,
        "ghStructure",
        json!({"operation":"tree","owner":"a","repo":"b","ref":sha}),
    )
    .await
    .expect("row");
    assert_eq!(
        row_status(&listed),
        "success",
        "{}",
        listed.structured_content
    );
    runtime.close().await;
}
