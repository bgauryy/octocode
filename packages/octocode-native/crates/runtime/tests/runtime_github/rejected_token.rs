//! A token GitHub refuses (401): the call that met it, and every later call
//! of the process that no longer sends it, say what GitHub said and how to
//! sign in, and lose nothing that needed no GitHub.
use crate::support::{FIXTURE_LIMITS, Workspace, call, next_input, row_data, row_status};
use octocode_native::runtime::ToolRuntime;
use octocode_providers::github::{CredentialStore, OAuthToken, StoredCredentials};
use octocode_runtime_base::config::RuntimeSurface;
use octocode_runtime_base::execution::RuntimeLimits;
use octocode_runtime_base::response::rows::{GITHUB_AUTH_RECOVERY_HINT, GITHUB_LOGIN_COMMAND};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub(super) const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
/// What GitHub says of the token: no tool's wording, so a test that finds it
/// has read GitHub's own answer.
pub(super) const SAID: &str = "Bad credentials, says the mock";

pub(super) fn refusal() -> ResponseTemplate {
    ResponseTemplate::new(401).set_body_json(json!({"message": SAID}))
}

/// A GitHub that refuses every request, an OSV that knows no advisory and a
/// registry with one package: `left-pad` names its GitHub repository and commit.
async fn refusing() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(path_regex("^/api/"))
        .respond_with(refusal())
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/querybatch"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"results": [{}]}"#)),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/left-pad/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "name": "left-pad", "version": "1.3.0", "gitHead": SHA,
            "repository": {"type": "git", "url": "https://github.com/a/b"}
        })))
        .mount(&server)
        .await;
    server
}

/// An MCP runtime of `workspace` that sends `token` (`None`: what the
/// credential stores hold).
fn runtime(workspace: &Workspace, server: &MockServer, token: Option<&str>) -> ToolRuntime {
    let mut env = vec![
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("OCTOCODE_ENABLE_SECURITY", "true".to_owned()),
        ("OCTOCODE_ALLOW_PRIVATE_REGISTRY", "true".to_owned()),
    ];
    match token {
        Some(token) => env.push(("GITHUB_TOKEN", token.to_owned())),
        None => env.push(("PATH", workspace.fake_gh_path())),
    }
    let mut config = workspace.config(&env);
    if token.is_none() {
        config.env.remove("GITHUB_TOKEN");
    }
    config.runtime_surface = RuntimeSurface::Mcp;
    ToolRuntime::with_limits(
        config,
        RuntimeLimits {
            osv_api: octocode_test_support::kept::<str>(format!("{}/v1", server.uri())),
            ..FIXTURE_LIMITS
        },
    )
    .expect("runtime")
}

/// One call of `rows`.
async fn batch(runtime: &ToolRuntime, tool: &str, rows: Value) -> Value {
    call(runtime, tool, json!({ "queries": rows }))
        .await
        .unwrap_or_else(|error| panic!("{tool} lost its answer: {error:?}"))
        .structured_content
        .to_string()
        .parse()
        .expect("reply")
}

/// Every securityCheck operation that reads GitHub.
fn checks() -> [Value; 5] {
    [
        json!({"operation": "package", "ecosystem": "GitHub Actions", "packageName": "a/b", "version": "1.2.3"}),
        json!({"operation": "url", "url": "https://github.com/a/b"}),
        json!({"operation": "advisory", "id": "GHSA-29mw-wpgm-hmr9", "owner": "a", "repo": "b"}),
        json!({"operation": "commit", "ref": SHA, "owner": "a", "repo": "b"}),
        json!({"operation": "repository", "owner": "a", "repo": "b"}),
    ]
}

/// Each check answers, as the first call, after another tool met the refusal,
/// and in a new runtime of the same home: GitHub's part says why GitHub did
/// not answer and how to sign in, and offers no retry, which could only fail.
#[tokio::test]
async fn a_security_check_says_why_github_refused_in_any_order() {
    let server = refusing().await;
    for check in checks() {
        let workspace = Workspace::new();
        let read = json!({"owner": "a", "repo": "b", "path": "README.md", "ref": SHA});
        for (order, before) in [
            ("first", None),
            ("after a read", Some(&read)),
            ("new", None),
        ] {
            let runtime = runtime(&workspace, &server, Some("refused-token"));
            if let Some(read) = before {
                let met = call(&runtime, "ghGetFileContent", read.clone())
                    .await
                    .expect("row");
                assert_eq!(row_status(&met), "error");
            }
            let reply = batch(&runtime, "securityCheck", json!([check])).await;
            let text = reply.to_string();
            for said in [SAID, GITHUB_LOGIN_COMMAND] {
                assert_eq!(text.matches(said).count(), 1, "{order}: {said}: {reply}");
            }
            let data = &reply["results"][0]["data"];
            let answer = data["answer"].as_str().unwrap_or_default();
            assert!(
                !answer.contains("GitHub did not answer"),
                "{order}: {reply}"
            );
            if check["operation"] != "advisory" {
                let github = data["sources"]
                    .as_array()
                    .expect("reported sources")
                    .iter()
                    .filter(|entry| entry["source"] == "github")
                    .collect::<Vec<_>>();
                assert_eq!(github.len(), 1, "{order}: {reply}");
                assert_eq!(github[0]["errorCode"], "authentication", "{order}: {reply}");
                if check["operation"] == "package" {
                    assert!(
                        data["sources"].as_array().expect("sources").iter().any(
                            |entry| entry["source"] == "osv" && entry["status"] == "notCovered"
                        ),
                        "{order}: {reply}"
                    );
                }
            }
            assert!(data.get("next").is_none(), "{order}: {reply}");
            assert!(data.get("retryable").is_none(), "{order}: {reply}");
            runtime.close().await;
        }
    }
}

/// What needs no GitHub is answered beside a refused token, as beside any
/// other GitHub failure: the two replies differ in GitHub's own part alone.
#[tokio::test]
async fn a_security_check_keeps_what_needs_no_github() {
    let refused = refusing().await;
    let down = MockServer::builder().start().await;
    Mock::given(path_regex("^/api/"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "down"})))
        .mount(&down)
        .await;
    Mock::given(path_regex("^/v1/"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"results": [{}]}"#)),
        )
        .mount(&down)
        .await;
    for check in checks() {
        let mut fields = Vec::new();
        for server in [&refused, &down] {
            let workspace = Workspace::new();
            let runtime = runtime(&workspace, server, Some("a-token"));
            let reply = batch(&runtime, "securityCheck", json!([check])).await;
            let mut data = reply["results"][0]["data"].clone();
            let data = data.as_object_mut().expect("data");
            for of_failure in [
                "next",
                "retryable",
                "warnings",
                "sources",
                "hints",
                "error",
                "errorCode",
                "errorClass",
                "httpStatus",
                "observedAt",
            ] {
                data.remove(of_failure);
            }
            // The answer names GitHub's part in its own words of each failure.
            if let Some(answer) = data.get_mut("answer") {
                let said = answer.as_str().expect("answer").to_owned();
                *answer =
                    json!(said.replace("GitHub refused the request", "GitHub did not answer"));
            }
            fields.push(json!(data));
            runtime.close().await;
        }
        assert_eq!(fields[0], fields[1], "{check}");
    }
}

/// A row with work left keeps it when another row of the call could not use
/// the refused token: the reply is served whole, and its continuation opens.
#[tokio::test]
async fn a_batch_keeps_its_answers_and_its_continuation() {
    let server = refusing().await;
    for (answer, times) in [
        (ResponseTemplate::new(503), 1),
        (
            ResponseTemplate::new(200).set_body_json(json!({"name": "busy", "version": "2.0.0"})),
            u64::MAX,
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/busy/latest"))
            .respond_with(answer)
            .up_to_n_times(times)
            .mount(&server)
            .await;
    }
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, Some("refused-token"));
    let read = json!({"owner": "a", "repo": "b", "path": "README.md", "ref": SHA});
    call(&runtime, "ghGetFileContent", read).await.expect("row");
    let package = |name: &str| {
        json!({"operation": "resolve", "ecosystem": "npm", "packageName": name,
            "registryUrl": server.uri()})
    };
    let reply = batch(
        &runtime,
        "artifactSearch",
        json!([package("left-pad"), package("busy")]),
    )
    .await;
    let answered = &reply["results"][0]["data"]["artifacts"][0];
    assert_eq!(answered["version"], "1.3.0", "{reply}");
    // What GitHub was asked of the package says why it is unknown.
    let said = reply["results"][0].to_string();
    for known in [SAID, GITHUB_LOGIN_COMMAND] {
        assert!(said.contains(known), "{known}: {reply}");
    }
    let retry = reply["results"][1]["data"]["next"]["retry"]["input"].clone();
    assert!(retry["cursor"].is_string(), "{reply}");
    let again = call(&runtime, "artifactSearch", retry)
        .await
        .expect("the retry opens");
    assert_eq!(
        row_data(&again)["artifacts"][0]["version"],
        "2.0.0",
        "{}",
        again.structured_content
    );
    runtime.close().await;
}

/// GitHub refuses the stored token for one row of a call and answers another
/// with it, so no one identity stands behind the reply. The answered row is
/// served with its next page, which is read with the credential in use then.
#[tokio::test]
async fn a_token_refused_for_one_row_costs_no_other_row_its_next_page() {
    let server = MockServer::builder().start().await;
    let commit = |sha: &str, message: &str| {
        json!({"sha": sha, "commit": {"message": message,
            "author": {"name": "Ada", "date": "2026-12-01T00:00:00Z"},
            "committer": {"name": "Ada", "date": "2026-12-01T00:00:00Z"}}})
    };
    let commits = format!("{}/api/v3/repos/a/b/commits", server.uri());
    for token in ["stored-token", "synthetic-gh-credential"] {
        let read = || {
            Mock::given(method("GET"))
                .and(path("/api/v3/repos/a/b/commits"))
                .and(header("authorization", format!("Bearer {token}")))
        };
        read()
            .and(query_param("page", "2"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([commit(&"b".repeat(40), "second")])),
            )
            .mount(&server)
            .await;
        read()
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([commit(SHA, "first")]))
                    .insert_header(
                        "link",
                        format!("<{commits}?per_page=1&page=2>; rel=\"next\""),
                    ),
            )
            .mount(&server)
            .await;
    }
    Mock::given(path_regex("^/api/"))
        .respond_with(refusal())
        .with_priority(10)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    store_token(&workspace, "stored-token");
    let runtime = runtime(&workspace, &server, None);
    let row = |repo: &str| json!({"operation": "commit", "owner": "a", "repo": repo, "limit": 1});
    let reply = batch(&runtime, "ghSearchHistory", json!([row("other"), row("b")])).await;
    assert!(reply.to_string().contains(SAID), "{reply}");
    assert!(reply.to_string().contains("first"), "{reply}");
    let next = next_input(&reply).expect("the answered row reads on");
    let page = call(&runtime, "ghSearchHistory", next)
        .await
        .expect("the page opens");
    assert!(
        page.structured_content.to_string().contains("second"),
        "{}",
        page.structured_content
    );
    runtime.close().await;
}

/// Keep `token` as the one a login stored in `workspace`'s home.
pub(super) fn store_token(workspace: &Workspace, token: &str) {
    CredentialStore::new(&workspace.home)
        .save(&StoredCredentials {
            hostname: "127.0.0.1".into(),
            username: "fixture".into(),
            token: OAuthToken {
                token: token.into(),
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
        .expect("stored token");
}

/// Whichever tool met the refusal, a later call repeats what GitHub said,
/// never what that tool made of it.
#[tokio::test]
async fn a_later_call_repeats_githubs_words_whatever_tool_met_them() {
    let server = refusing().await;
    let commit = json!({"operation": "commit", "owner": "a", "repo": "b", "ref": SHA});
    for (tool, query) in [
        (
            "ghSearchHistory",
            json!({"operation":"codeScanningAlert","owner":"a","repo":"b"}),
        ),
        (
            "ghSearchHistory",
            json!({"operation":"dependabotAlert","owner":"a","repo":"b"}),
        ),
        (
            "ghSearchHistory",
            json!({"operation":"workflowRun","owner":"a","repo":"b"}),
        ),
        (
            "ghSearchRepo",
            json!({"operation":"search","keywords":["x"]}),
        ),
        (
            "ghSearchCode",
            json!({"owner":"a","repo":"b","keywords":["x"]}),
        ),
        (
            "ghStructure",
            json!({"operation":"tree","owner":"a","repo":"b","path":""}),
        ),
        ("ghGetHistoryItem", commit.clone()),
    ] {
        let workspace = Workspace::new();
        let runtime = runtime(&workspace, &server, Some("refused-token"));
        call(&runtime, tool, query.clone()).await.expect("row");
        let sent = server.received_requests().await.expect("requests").len();
        let later = call(&runtime, "ghGetHistoryItem", commit.clone())
            .await
            .expect("row");
        let data = row_data(&later);
        let error = data["error"].as_str().expect("error");
        assert!(
            error.starts_with(&format!("GitHub authentication required: {SAID} (")),
            "{tool} {query}: {error}"
        );
        assert_eq!(data["hints"], json!([GITHUB_AUTH_RECOVERY_HINT]), "{data}");
        assert_eq!(
            server.received_requests().await.expect("requests").len(),
            sent,
            "the refused token is not sent again"
        );
        runtime.close().await;
    }
}
