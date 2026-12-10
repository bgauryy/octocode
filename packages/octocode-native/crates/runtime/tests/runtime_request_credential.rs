//! A host-supplied per-request GitHub token (`admit_with({githubToken})`): the
//! request's only credential, isolated per token, never echoed, never
//! replaced by an ambient credential.
use crate::support::{Workspace, envelope, row_data, row_status};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::{Channel, RuntimeError, ToolRuntime};
use octocode_runtime_base::response::outcome::ToolOutcome;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

async fn read_as(runtime: &ToolRuntime, token: &str, file: &str) -> ToolOutcome {
    let admission = runtime
        .admit_with("req".into(), Some(json!({"githubToken": token})))
        .expect("admitted");
    runtime
        .execute(
            admission,
            "ghGetFileContent".into(),
            envelope(json!({"owner":"a","repo":"b","path":file,"ref":SHA})),
            Channel::Cli,
        )
        .await
        .expect("row result")
}

async fn sends_by(server: &MockServer, token: &str) -> usize {
    sends_matching(server, token, |_| true).await
}

/// The REST (`GET`) requests `token` sent about the file `name`, in their
/// path or query (a contents read or a `commits?path=` lookup): the `core`
/// quota's, apart from GraphQL's own bucket.
async fn gets_for(server: &MockServer, token: &str, name: &str) -> usize {
    sends_matching(server, token, |request| {
        request.method == "GET" && request.url.as_str().contains(name)
    })
    .await
}

async fn sends_matching(
    server: &MockServer,
    token: &str,
    keep: impl Fn(&wiremock::Request) -> bool,
) -> usize {
    let bearer = format!("Bearer {token}");
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| {
            keep(request)
                && request
                    .headers
                    .get("authorization")
                    .is_some_and(|value| value == bearer.as_str())
        })
        .count()
}

fn file(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "type":"file","encoding":"base64","content":STANDARD.encode(body),
        "size":body.len(),"sha":"a".repeat(40),"path":"secret.txt"
    }))
}

/// Two callers of one runtime get separate cache and rate-limit partitions:
/// B never sees A's cached private file, and A's spent quota never blocks B.
#[tokio::test]
async fn request_tokens_get_isolated_cache_and_rate_partitions() {
    let server = MockServer::builder().start().await;
    let (alice, bob) = ("request-token-alice", "request-token-bob");
    let (carol, dave) = ("request-token-carol", "request-token-dave");
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/secret.txt"))
        .and(header("authorization", format!("Bearer {alice}").as_str()))
        .respond_with(file("alice private body\n"))
        .mount(&server)
        .await;
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    Mock::given(method("GET"))
        .and(header("authorization", format!("Bearer {carol}").as_str()))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", reset.to_string().as_str())
                .insert_header("x-ratelimit-resource", "core")
                .set_body_json(json_fixture(r#"{"message": "API rate limit exceeded"}"#)),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/open.txt"))
        .and(header("authorization", format!("Bearer {dave}").as_str()))
        .respond_with(file("dave body\n"))
        .mount(&server)
        .await;
    for name in ["secret.txt", "open.txt"] {
        octocode_test_support::mock_http::list_in_trees(&server, "a", "b", name).await;
    }
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .with_priority(10)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    // A spent quota's refusal needs a caller budget the reset falls past:
    // without one (B75) a quota wait keeps waiting until the reset or a
    // cancel.
    let runtime = workspace
        .runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))])
        .with_request_budget(std::time::Duration::from_secs(300))
        .expect("caller budget");

    let first = read_as(&runtime, alice, "secret.txt").await;
    assert_eq!(
        row_status(&first),
        "success",
        "{}",
        first.structured_content
    );
    assert_eq!(
        row_data(&first)["content"],
        octocode_runtime_base::response::numbered::fixture_rows("1\talice private body\n")
    );
    let other = read_as(&runtime, bob, "secret.txt").await;
    assert_eq!(row_status(&other), "error", "{}", other.structured_content);
    assert!(
        !other
            .structured_content
            .to_string()
            .contains("alice private")
    );
    assert!(
        sends_by(&server, bob).await >= 1,
        "bob's read reached GitHub"
    );

    // One read fans out to several requests (the link check's tree, content,
    // last-change lookups); how many of them leave before the first 403 spends
    // the `core` quota depends on scheduling, and a straggler may arrive after
    // the read returns. So the second read asks for a file in a folder the
    // first never names: whatever the first read still has in flight names no
    // `sub`, and a spent quota sends no REST request for `sub/other.txt`
    // (GraphQL has its own quota).
    for name in ["open.txt", "sub/other.txt"] {
        let spent = read_as(&runtime, carol, name).await;
        assert_eq!(
            row_data(&spent)["errorCode"],
            "rateLimited",
            "{}",
            spent.structured_content
        );
    }
    assert!(
        sends_by(&server, carol).await >= 1,
        "carol's first read reached GitHub"
    );
    assert_eq!(
        gets_for(&server, carol, "sub").await,
        0,
        "a spent quota refuses without sending"
    );
    let fresh = read_as(&runtime, dave, "open.txt").await;
    assert_eq!(
        row_status(&fresh),
        "success",
        "{}",
        fresh.structured_content
    );
    assert_eq!(
        sends_by(&server, &workspace.token).await,
        0,
        "the ambient token is never sent"
    );
    runtime.close().await;
}

/// GitHub rejects a supplied token: the row is an auth error with a hint for
/// a remote caller, the token is never echoed, and nothing falls back to the
/// env, stored, or `gh` credential. The rejected token stays the request's
/// credential on the next call (it is not added to the shared rejected set).
#[cfg(unix)]
#[tokio::test]
async fn rejected_request_token_never_falls_back_or_echoes() {
    let server = MockServer::builder().start().await;
    let bad = format!("ghp_{}", "Z".repeat(36));
    // GitHub refuses the token on every endpoint, its GraphQL one included.
    Mock::given(wiremock::matchers::any())
        .and(header("authorization", format!("Bearer {bad}").as_str()))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"message": format!("Bad credentials {bad}")})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(file("ambient body\n"))
        .with_priority(10)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let mut config = workspace.config(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("PATH", workspace.fake_gh_path()),
    ]);
    config.runtime_surface = octocode_runtime_base::config::RuntimeSurface::Mcp;
    let runtime = ToolRuntime::with_limits(config, crate::support::FIXTURE_LIMITS).unwrap();

    for _ in 0..2 {
        let admission = runtime
            .admit_with("req".into(), Some(json!({"githubToken": bad})))
            .unwrap();
        let tool = "ghGetFileContent";
        let result = octocode_native::runtime::error::mcp_result(
            tool,
            runtime
                .execute(
                    admission,
                    tool.into(),
                    envelope(json!({"owner":"a","repo":"b","path":"x.txt","ref":SHA})),
                    Channel::Mcp,
                )
                .await,
        )
        .unwrap();
        let text = result.text;
        assert!(!text.contains(&bad), "token echoed: {text}");
        assert!(!text.contains("ambient body"), "fell back: {text}");
        assert!(!text.contains("auth login"), "local-only hint: {text}");
        let payload: Value = serde_json::from_str(&text).expect("MCP JSON text");
        let data = &payload["results"][0]["data"];
        assert_eq!(data["errorCode"], "authentication", "{text}");
        assert!(text.contains("supplied with this request"), "{text}");
    }
    // Each call sends the supplied token on its first request for the file
    // (its GraphQL read with its folder's tree, else the REST link check
    // before a content read), the rejection ends the call, and nothing else
    // carries it: a read at a full SHA resolves no ref and asks no
    // last-change date.
    let bearer = format!("Bearer {bad}");
    let requests = server.received_requests().await.unwrap();
    let by_bad = requests
        .iter()
        .filter(|request| {
            request
                .headers
                .get("authorization")
                .is_some_and(|value| value == bearer.as_str())
        })
        .map(|request| request.url.path())
        .collect::<Vec<_>>();
    assert_eq!(by_bad.len(), 2, "one rejected request per call: {by_bad:?}");
    assert!(
        by_bad
            .iter()
            .all(|path| *path == "/api/graphql" || path.starts_with("/api/v3/repos/a/b/")),
        "{by_bad:?}"
    );
    assert_eq!(
        sends_by(&server, &bad).await,
        by_bad.len(),
        "the supplied token, every time, on nothing else"
    );
    assert_eq!(
        sends_by(&server, &workspace.token).await,
        0,
        "no env fallback"
    );
    assert!(!workspace.home.join("gh-calls").exists(), "no gh fallback");
    runtime.close().await;
}

/// Request options are strict and never echoed: an unknown key or a blank
/// token is refused before any work (a typo must not mean ambient fallback).
#[tokio::test]
async fn request_options_are_strict_and_never_echoed() {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[]);
    let secret = format!("ghp_{}", "Q".repeat(36));
    for options in [
        json!({"githubTok": secret}),
        json_fixture(r#"{"githubToken": "  "}"#),
        json_fixture(r#"{"githubToken": 5}"#),
    ] {
        let error: RuntimeError = runtime
            .admit_with("req".into(), Some(options))
            .err()
            .expect("refused");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert!(!error.message.contains(&secret), "{}", error.message);
    }
    assert!(runtime.admit_with("req".into(), Some(Value::Null)).is_ok());
    runtime.close().await;
}
