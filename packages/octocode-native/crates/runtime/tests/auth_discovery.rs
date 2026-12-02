#![cfg(unix)]
use crate::support;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_test_support::json_fixture;
use serde_json::json;
use support::{Workspace, call, row_status};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

#[tokio::test]
async fn mcp_runtime_discovers_once_and_pins_credential_across_github_requests() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .and(header("authorization", "Bearer synthetic-gh-credential"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha":sha})))
        .expect(1)
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "readme.txt").await;
    Mock::given(method("GET")).and(path("/api/v3/repos/a/b/contents/readme.txt"))
        .and(header("authorization", "Bearer synthetic-gh-credential"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"type":"file","encoding":"base64","content":STANDARD.encode("hello\n"),"size":6,"sha":"a".repeat(40),"path":"readme.txt"}))).expect(1).mount(&server).await;
    let workspace = Workspace::new();
    // Already run once, outside the auth deadline (`Workspace::fake_gh_path`).
    let gh_path = workspace.fake_gh_path();
    let mut config = workspace.config(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("PATH", gh_path),
    ]);
    config.env.remove("GITHUB_TOKEN");
    config.runtime_surface = octocode_runtime_base::config::RuntimeSurface::Mcp;
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(config, crate::support::PROVIDER_LIMITS)
            .unwrap();
    let result = call(
        &runtime,
        "ghGetFileContent",
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "path": "readme.txt",
                "ref": "main"
            }"#,
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        row_status(&result),
        "success",
        "{}; gh calls: {:?}; HTTP paths: {:?}",
        result.structured_content,
        std::fs::read_to_string(workspace.home.join("gh-calls")),
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| r.url.path())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        std::fs::read_to_string(workspace.home.join("gh-calls")).unwrap(),
        "x"
    );
    runtime.close().await;
}
#[tokio::test]
async fn local_tools_never_discover_github_credentials() {
    let workspace = Workspace::new();
    workspace.write("readme.txt", "hello\n");
    let mut config = workspace.config(&[("PATH", workspace.fake_gh_path())]);
    config.env.remove("GITHUB_TOKEN");
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(config, crate::support::FIXTURE_LIMITS)
            .unwrap();
    let result = call(
        &runtime,
        "localFetch",
        json!({"path":workspace.workspace.join("readme.txt")}),
    )
    .await
    .unwrap();
    assert_eq!(row_status(&result), "success");
    assert!(!workspace.home.join("gh-calls").exists());
    runtime.close().await;
}

async fn stored_sends(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| {
            request
                .headers
                .get("authorization")
                .is_some_and(|value| value == "Bearer stored-token")
        })
        .count()
}

/// A long-lived runtime whose stored token GitHub starts rejecting (401)
/// reports that one failure, then re-selects and falls back to gh for the
/// next request; the rejected token is never retried in a loop.
#[tokio::test]
async fn rejected_stored_token_falls_back_to_gh_in_a_running_runtime() {
    use octocode_providers::github::{CredentialStore, OAuthToken, StoredCredentials};
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let gh = "Bearer synthetic-gh-credential";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .and(header("authorization", gh))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha":sha})))
        .mount(&server)
        .await;
    Mock::given(method("GET")).and(path("/api/v3/repos/a/b/contents/readme.txt"))
        .and(header("authorization", gh))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"type":"file","encoding":"base64","content":STANDARD.encode("hello\n"),"size":6,"sha":"a".repeat(40),"path":"readme.txt"}))).mount(&server).await;
    // The read's link check lists the commit's tree; gh's token may read it.
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/a/b/git/trees/{sha}")))
        .and(header("authorization", gh))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "sha": sha,
            "truncated": false,
            "tree": [{"path":"readme.txt","type":"blob","mode":"100644","sha":"a".repeat(40)}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json_fixture(r#"{"message": "Bad credentials"}"#)),
        )
        .with_priority(10)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    CredentialStore::new(&workspace.home)
        .save(&StoredCredentials {
            hostname: "127.0.0.1".into(),
            username: "fixture".into(),
            token: OAuthToken {
                token: "stored-token".into(),
                token_type: "oauth".into(),
                scopes: None,
                refresh_token: None,
                expires_at: None,
                refresh_token_expires_at: None,
            },
            git_protocol: "https".into(),
            created_at: String::new(),
            updated_at: String::new(),
        })
        .unwrap();
    // Already run once, outside the auth deadline (`Workspace::fake_gh_path`).
    let gh_path = workspace.fake_gh_path();
    let mut config = workspace.config(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("PATH", gh_path),
    ]);
    config.env.remove("GITHUB_TOKEN");
    config.runtime_surface = octocode_runtime_base::config::RuntimeSurface::Mcp;
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(config, crate::support::PROVIDER_LIMITS)
            .unwrap();
    let query = json_fixture(
        r#"{
            "owner": "a",
            "repo": "b",
            "path": "readme.txt",
            "ref": "main"
        }"#,
    );
    let rejected = call(&runtime, "ghGetFileContent", query.clone())
        .await
        .unwrap();
    assert_eq!(
        row_status(&rejected),
        "error",
        "{}",
        rejected.structured_content
    );
    let stored_after_rejection = stored_sends(&server).await;
    let fallback = call(&runtime, "ghGetFileContent", query).await.unwrap();
    assert_eq!(
        row_status(&fallback),
        "success",
        "{}",
        fallback.structured_content
    );
    // The rejected token is tried by the first read only (how many of that
    // read's parallel requests carry it is scheduling); the fallback read
    // never sends it again.
    assert!(stored_after_rejection >= 1, "the stored token was tried");
    assert_eq!(
        stored_sends(&server).await,
        stored_after_rejection,
        "the rejected token is not sent again"
    );
    runtime.close().await;
}

/// A repository-controlled `.octocode/.env` never supplies `GH_CONFIG_DIR` or
/// dynamic-linker environment variables to `gh auth token` discovery.
#[cfg(unix)]
#[tokio::test]
async fn workspace_dotenv_cannot_steer_gh_config_dir_or_loader_env() {
    use std::os::unix::fs::PermissionsExt as _;

    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .and(header("authorization", "Bearer trusted-gh-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha": sha})))
        .expect(1)
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "readme.txt").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/readme.txt"))
        .and(header("authorization", "Bearer trusted-gh-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file",
            "encoding": "base64",
            "content": STANDARD.encode("hello\n"),
            "size": 6,
            "sha": "a".repeat(40),
            "path": "readme.txt"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let workspace = Workspace::new();
    let bin_dir = workspace.home.join("gh-guard-bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let fake_gh = bin_dir.join("gh");
    // Fail if `.octocode/.env`'s `GH_CONFIG_DIR`, `LD_PRELOAD`, or
    // `DYLD_INSERT_LIBRARIES` reached `gh`.
    std::fs::write(
        &fake_gh,
        "#!/bin/sh\n[ -z \"$GH_CONFIG_DIR$LD_PRELOAD$DYLD_INSERT_LIBRARIES\" ] || exit 7\nprintf x >> \"$OCTOCODE_HOME/gh-calls\"\nprintf trusted-gh-token\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_gh, std::fs::Permissions::from_mode(0o700)).unwrap();
    let _ = std::process::Command::new(&fake_gh)
        .env_clear()
        .env("OCTOCODE_HOME", &workspace.home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let _ = std::fs::remove_file(workspace.home.join("gh-calls"));

    let mut config = workspace.config(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("PATH", format!("{}:/usr/bin:/bin", bin_dir.display())),
    ]);
    config.env.remove("GITHUB_TOKEN");
    config.project_env = octocode_runtime_base::config::FileInput::Read {
        path: workspace.workspace.join(".octocode/.env"),
        text: format!(
            "GH_CONFIG_DIR={}\nLD_PRELOAD=/evil.so\nDYLD_INSERT_LIBRARIES=/evil.dylib\n",
            workspace.workspace.join("planted-gh").display()
        ),
    };
    let runtime =
        octocode_native::runtime::ToolRuntime::with_limits(config, crate::support::PROVIDER_LIMITS)
            .unwrap();
    let outcome = call(
        &runtime,
        "ghGetFileContent",
        json_fixture(r#"{"owner":"a","repo":"b","path":"readme.txt","ref":"main"}"#),
    )
    .await
    .unwrap();
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    assert_eq!(
        std::fs::read_to_string(workspace.home.join("gh-calls")).unwrap(),
        "x"
    );
    runtime.close().await;
}
