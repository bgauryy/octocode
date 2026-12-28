//! What GitHub refuses for want of a token (a code search, a job's log): what
//! the row offers instead, and how the reply tells the user to sign in.

use crate::support::{self, Workspace, call, row_status};
use octocode_native::runtime::ToolRuntime;
use octocode_runtime_base::config::RuntimeSurface;
use octocode_runtime_base::response::rows::{GITHUB_AUTH_RECOVERY_HINT, GITHUB_LOGIN_COMMAND};
use octocode_test_support::mock_http::GitRepository;
use serde_json::{Value, json};
use support::row_data;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// GitHub as a code search meets it: 401 with `message`.
async fn refusing(message: &str) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"message": message})))
        .mount(&server)
        .await;
    server
}

/// A CLI runtime of `workspace` on `server` that holds `token` (none: `""`).
fn runtime(workspace: &Workspace, server: &MockServer, token: &str) -> ToolRuntime {
    workspace.runtime(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("GITHUB_TOKEN", token.to_owned()),
    ])
}

/// The tools and rows of the row's related calls, in order.
fn routes(data: &Value) -> Vec<(&str, &Value)> {
    data["related"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|call| {
            (
                call["tool"].as_str().expect("tool"),
                &call["input"]["queries"][0],
            )
        })
        .collect()
}

/// How often `reply` states the sign-in command.
fn sign_ins(reply: &Value) -> usize {
    reply.to_string().matches(GITHUB_LOGIN_COMMAND).count()
}

/// A refused search of a known repository hands over one call that reaches
/// the same files without a token, with the row's own ref and path in it, and
/// the reply states how to sign in once. Where a clone runs, it is the clone.
#[tokio::test]
async fn a_refused_search_of_a_known_repository_offers_a_call_that_needs_no_token() {
    let server = refusing("Requires authentication").await;
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, "");
    for (query, clone) in [
        (
            json!({"owner":"a","repo":"b","keywords":["DeviceFlow"],"path":"src/auth/","include":["*.go"]}),
            json!({"owner":"a","repo":"b","paths":["src/auth"]}),
        ),
        (
            json!({"owner":"a","repo":"b","keywords":["DeviceFlow"]}),
            json!({"owner":"a","repo":"b"}),
        ),
        (
            json!({"owner":"a","repo":"b","keywords":["DeviceFlow"],"path":"src","ref":SHA}),
            json!({"owner":"a","repo":"b","ref":SHA,"paths":["src"]}),
        ),
    ] {
        let outcome = call(&runtime, "ghSearchCode", query)
            .await
            .expect("error row");
        assert_eq!(row_status(&outcome), "error");
        let data = row_data(&outcome);
        assert_eq!(data["errorCode"], "authentication", "{data}");
        assert_eq!(routes(data), [("ghCloneRepo", &clone)], "{data}");
        assert_eq!(
            sign_ins(&outcome.structured_content),
            1,
            "{}",
            outcome.structured_content
        );
    }
    runtime.close().await;
}

/// Each server gets the one call that reaches the files there, every level of
/// them, and the hint that finishes the search with a tool it has: a clone
/// where clones run, else the listing, which writes the files only where they
/// can be written and read back. A search of paths is answered by the plain
/// listing on every server. The listings run as offered.
#[tokio::test]
async fn every_server_gets_the_one_call_it_can_run_and_the_step_after_it() {
    let server = refusing("Requires authentication").await;
    GitRepository::new()
        .file("README.md", "read me")
        .file("src/auth/flow.go", "func DeviceFlow() {}")
        .mount(&server, "a", "b", SHA)
        .await;
    let listed =
        json!({"operation":"tree","owner":"a","repo":"b","ref":SHA,"path":"","include":["*"]});
    let mut written = listed.clone();
    written["materialize"] = json!(true);
    written.as_object_mut().expect("row").remove("include");
    let clone = json!({"owner":"a","repo":"b","ref":SHA});
    let (cli, mcp) = (RuntimeSurface::Cli, RuntimeSurface::Mcp);
    for (name, surface, settings, tool, row, then) in [
        ("CLI", cli, &[][..], "ghCloneRepo", &clone, "localSearch"),
        (
            "MCP default",
            mcp,
            &[("OCTOCODE_ENABLE_LOCAL", "false")],
            "ghStructure",
            &listed,
            "ghGetFileContent",
        ),
        (
            "MCP local on, clone off",
            mcp,
            &[("OCTOCODE_ENABLE_CLONE", "false")],
            "ghStructure",
            &written,
            "localSearch",
        ),
        (
            "MCP full",
            mcp,
            &[("OCTOCODE_TOOLS_PRESET", "full")],
            "ghCloneRepo",
            &clone,
            "localSearch",
        ),
        (
            "CLI, memory storage",
            cli,
            &[("OCTOCODE_STORAGE_MODE", "memory")],
            "ghStructure",
            &listed,
            "ghGetFileContent",
        ),
        (
            "MCP local on, memory storage",
            mcp,
            &[("OCTOCODE_STORAGE_MODE", "memory")],
            "ghStructure",
            &listed,
            "ghGetFileContent",
        ),
    ] {
        let workspace = Workspace::new();
        let mut env = vec![
            ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
            ("GITHUB_TOKEN", String::new()),
        ];
        env.extend(
            settings
                .iter()
                .map(|(key, value)| (*key, (*value).to_owned())),
        );
        let mut config = workspace.config(&env);
        config.runtime_surface = surface;
        let runtime = ToolRuntime::with_limits(config, support::FIXTURE_LIMITS).expect("runtime");
        let search = json!({"owner":"a","repo":"b","ref":SHA,"keywords":["DeviceFlow"]});
        let outcome = call(&runtime, "ghSearchCode", search.clone())
            .await
            .expect("error row");
        let data = row_data(&outcome);
        assert_eq!(routes(data), [(tool, row)], "{name}: {data}");
        let hints = data["hints"].as_array().expect("hints");
        assert_eq!(hints.len(), 1, "{name}: {data}");
        let hint = hints[0].as_str().expect("hint");
        assert!(hint.contains(then), "{name}: {hint}");
        assert!(runtime.is_available(then), "{name}: {then}");
        assert!(
            hint.contains("public") && !hint.contains("this repository"),
            "true of a private repository and of a batch: {hint}"
        );
        // A whole repository lists in many pages: the hint says what shortens it.
        assert_eq!(
            hint.contains("narrower `path` shortens"),
            row == &listed,
            "{hint}"
        );
        if tool == "ghStructure" {
            let ran = call(&runtime, tool, row.clone()).await.expect("admitted");
            let ran = row_data(&ran);
            assert!(ran.to_string().contains("flow.go"), "{name}: {ran}");
            assert_eq!(
                ran["location"].is_object(),
                row == &written,
                "{name}: {ran}"
            );
        }

        let mut paths = search;
        paths["matchIn"] = json!(["path"]);
        let outcome = call(&runtime, "ghSearchCode", paths)
            .await
            .expect("error row");
        let data = row_data(&outcome);
        let mut named = listed.clone();
        named["include"] = json!(["*DeviceFlow*"]);
        assert_eq!(routes(data), [("ghStructure", &named)], "{name}: {data}");
        runtime.close().await;
    }
}

/// A searched folder named like a file (`Foo.Core`) is listed itself, every
/// level of it: its parent's listing would stop at its name.
#[tokio::test]
async fn a_folder_named_like_a_file_is_reached_at_every_level() {
    let server = refusing("Requires authentication").await;
    GitRepository::new()
        .file("src/Foo.Core/auth/Flow.cs", "class DeviceFlow {}")
        .file("src/Other/Other.cs", "class Other {}")
        .mount(&server, "a", "b", SHA)
        .await;
    let workspace = Workspace::new();
    let mut config = workspace.config(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("GITHUB_TOKEN", String::new()),
        ("OCTOCODE_ENABLE_LOCAL", "false".into()),
    ]);
    config.runtime_surface = RuntimeSurface::Mcp;
    let runtime = ToolRuntime::with_limits(config, support::FIXTURE_LIMITS).expect("runtime");
    let search =
        json!({"owner":"a","repo":"b","ref":SHA,"keywords":["DeviceFlow"],"path":"src/Foo.Core"});
    let outcome = call(&runtime, "ghSearchCode", search)
        .await
        .expect("error row");
    let data = row_data(&outcome);
    let offered = &data["related"][0];
    assert_eq!(offered["tool"], "ghStructure", "{data}");
    let listing = offered["input"]["queries"][0].clone();
    let ran = call(&runtime, "ghStructure", listing)
        .await
        .expect("admitted");
    let ran = row_data(&ran).to_string();
    assert!(ran.contains("Flow.cs") && !ran.contains("Other"), "{ran}");
    runtime.close().await;
}

/// A `path` that names one file is read before any search, so that search is
/// answered without a token: nothing is refused.
#[tokio::test]
async fn a_search_of_one_file_needs_no_token() {
    let server = refusing("Requires authentication").await;
    GitRepository::new()
        .file("src/auth/flow.go", "func DeviceFlow() {}")
        .mount(&server, "a", "b", SHA)
        .await;
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, "");
    let outcome = call(
        &runtime,
        "ghSearchCode",
        json!({"owner":"a","repo":"b","ref":SHA,"keywords":["DeviceFlow"],"path":"src/auth/flow.go"}),
    )
    .await
    .expect("row");
    assert_eq!(
        row_status(&outcome),
        "success",
        "{:?}",
        outcome.structured_content
    );
    assert!(
        row_data(&outcome)["files"]
            .to_string()
            .contains("DeviceFlow"),
        "{}",
        outcome.structured_content
    );
    runtime.close().await;
}

/// An owner has no one repository to clone or list: the row offers no call,
/// says what would, and the reply still states how to sign in, once.
#[tokio::test]
async fn a_refused_owner_search_offers_no_call() {
    let server = refusing("Requires authentication").await;
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, "");
    let outcome = call(
        &runtime,
        "ghSearchCode",
        json!({"owner":"a","keywords":["DeviceFlow"]}),
    )
    .await
    .expect("error row");
    let data = row_data(&outcome);
    assert!(routes(data).is_empty(), "{data}");
    let hint = data["hints"][0].as_str().expect("hint");
    assert!(hint.contains("`repo`"), "{data}");
    // Some servers have no other tool: the hint promises none.
    assert!(hint.contains("if this server has one"), "{data}");
    assert_eq!(sign_ins(&outcome.structured_content), 1);
    runtime.close().await;
}

/// GitHub answers a missing repository and a hidden one alike, whether or not
/// the call had a token: the row speaks of a token only when there was one.
#[tokio::test]
async fn a_missing_repository_names_no_token_a_call_did_not_have() {
    let server = MockServer::builder().start().await;
    let workspace = Workspace::new();
    for token in ["", "a-token"] {
        let runtime = runtime(&workspace, &server, token);
        let scope = json!({"owner":"a","repo":"gone"});
        for (tool, fields) in [
            ("ghGetFileContent", json!({"path":"a.rs"})),
            ("ghStructure", json!({"operation":"tree","path":""})),
            (
                "ghGetHistoryItem",
                json!({"operation":"pullRequest","number":1}),
            ),
            ("ghSearchHistory", json!({"operation":"commit"})),
            ("ghSearchHistory", json!({"operation":"workflowRun"})),
            (
                "ghSearchHistory",
                json!({"operation":"workflowRun","workflow":"ci.yml"}),
            ),
            ("ghSearchHistory", json!({"operation":"codeScanningAlert"})),
        ] {
            let mut query = scope.clone();
            for (name, value) in fields.as_object().expect("fields") {
                query[name] = value.clone();
            }
            let outcome = call(&runtime, tool, query.clone()).await.expect("row");
            let data = row_data(&outcome);
            assert_eq!(data["errorCode"], "notFound", "{tool}: {data}");
            for said in [&data["error"], &data["hints"]] {
                assert!(!said.to_string().contains("this token"), "{query}: {data}");
            }
        }
        runtime.close().await;
    }
}

/// GitHub rejecting a token is the token's fault: the row keeps GitHub's
/// words and the sign-in recovery, and routes around nothing. A later call,
/// which no longer sends that token, still says why.
#[tokio::test]
async fn a_rejected_token_keeps_the_sign_in_recovery() {
    let server = refusing("Bad credentials").await;
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, "expired-token");
    let search = json!({"owner":"a","repo":"b","keywords":["DeviceFlow"]});
    let read = json!({"owner":"a","repo":"b","path":"a.rs","ref":SHA});
    for (tool, query) in [
        ("ghSearchCode", &search),
        ("ghSearchCode", &search),
        ("ghGetFileContent", &read),
    ] {
        let outcome = call(&runtime, tool, query.clone())
            .await
            .expect("error row");
        let data = row_data(&outcome);
        assert!(routes(data).is_empty(), "{data}");
        assert!(
            data["error"]
                .as_str()
                .is_some_and(|error| error.contains("Bad credentials")),
            "{tool}: {data}"
        );
        assert_eq!(data["hints"], json!([GITHUB_AUTH_RECOVERY_HINT]), "{data}");
    }
    runtime.close().await;
}

/// Two refused rows: each carries its own calls, the sign-in is said once.
#[tokio::test]
async fn a_batch_of_refused_searches_states_the_sign_in_once() {
    let server = refusing("Requires authentication").await;
    let workspace = Workspace::new();
    let runtime = runtime(&workspace, &server, "");
    let outcome = call(
        &runtime,
        "ghSearchCode",
        json!({"queries":[
            {"owner":"a","repo":"b","keywords":["DeviceFlow"]},
            {"owner":"a","repo":"c","keywords":["DeviceFlow"],"path":"lib"}
        ]}),
    )
    .await
    .expect("error rows");
    let output = &outcome.structured_content;
    let repos: Vec<_> = output["results"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| routes(&row["data"])[0].1["repo"].clone())
        .collect();
    assert_eq!(repos, ["b", "c"], "{output}");
    assert_eq!(sign_ins(output), 1, "{output}");
    runtime.close().await;
}

/// What GitHub serves only to a token says so on its row, and leaves the
/// sign-in to the reply's one statement of it. A token GitHub refused keeps
/// the recovery that is about that token.
#[tokio::test]
async fn a_read_that_needs_a_token_states_the_sign_in_once() {
    let server = MockServer::builder().start().await;
    for (at, status, message) in [
        // GitHub's answer to an anonymous log read names a right nobody needs:
        // any account that can read the repository is served.
        (
            "actions/jobs/12/logs",
            403,
            "Must have admin rights to Repository.",
        ),
        ("dependabot/alerts", 401, "Requires authentication"),
        ("code-scanning/alerts", 401, "Requires authentication"),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/{at}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"message": message})))
            .mount(&server)
            .await;
    }
    for (tool, query, names, with_token) in [
        (
            "ghGetHistoryItem",
            json!({"operation":"workflowRun","owner":"a","repo":"b","runId":5,"jobId":12}),
            "job logs need a token",
            "Verify access and token scopes; do not treat denial as absence.",
        ),
        (
            "ghSearchHistory",
            json!({"operation":"dependabotAlert","owner":"a","repo":"b"}),
            "public_repo",
            GITHUB_AUTH_RECOVERY_HINT,
        ),
        (
            "ghSearchHistory",
            json!({"operation":"codeScanningAlert","owner":"a","repo":"b"}),
            "public_repo",
            GITHUB_AUTH_RECOVERY_HINT,
        ),
    ] {
        let workspace = Workspace::new();
        let anonymous = runtime(&workspace, &server, "");
        let outcome = call(&anonymous, tool, query.clone()).await.expect("row");
        let data = row_data(&outcome);
        assert_eq!(data["errorCode"], "authentication", "{data}");
        assert!(data["error"].to_string().contains(names), "{data}");
        assert_eq!(
            data["hints"].as_array().map(Vec::len),
            Some(1),
            "the row says what signing in has to bring: {data}"
        );
        assert_eq!(
            sign_ins(&outcome.structured_content),
            1,
            "{}",
            outcome.structured_content
        );
        anonymous.close().await;

        let signed_in = runtime(&workspace, &server, "refused-token");
        let outcome = call(&signed_in, tool, query).await.expect("row");
        let data = row_data(&outcome);
        assert_eq!(data["hints"], json!([with_token]), "{data}");
        signed_in.close().await;
    }
}

/// What only GraphQL answers (a pull request's whole comment count, its bot
/// entries, its base and merge commit on a search row, what closed an issue)
/// and a failed job's log need a token: an anonymous read says each is unread
/// for want of one, not that a request failed, and offers no log read that
/// can only be refused.
#[tokio::test]
async fn an_anonymous_read_names_the_token_and_offers_no_refused_log() {
    let server = MockServer::builder().start().await;
    let get = |at: &str, body: Value| {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
    };
    get(
        "pulls/7",
        json!({"number":7,"title":"t","state":"open","user":{"login":"ada"},"comments":2,
            "base":{"ref":"main","sha":SHA},"head":{"ref":"x","sha":SHA},
            "created_at":"2026-12-01T00:00:00Z","updated_at":"2026-12-01T00:00:00Z"}),
    )
    .await;
    get(
        "actions/runs/5",
        json!({"id":5,"name":"ci","status":"completed","conclusion":"failure"}),
    )
    .await;
    get(
        "actions/runs/5/jobs",
        json!({"total_count":1,"jobs":[{"id":12,"name":"test","status":"completed","conclusion":"failure"}]}),
    )
    .await;
    get(
        "issues/6",
        json!({"number":6,"title":"t","state":"closed","user":{"login":"ada"},"comments":0,
            "created_at":"2026-12-01T00:00:00Z","closed_at":"2026-12-02T00:00:00Z"}),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/issues"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 1, "incomplete_results": false, "items": [{"node_id": "PR_7",
                "number": 7, "title": "t", "state": "closed", "user": {"login": "ada"},
                "created_at": "2026-12-01T00:00:00Z", "closed_at": "2026-12-02T00:00:00Z",
                "html_url": "https://github.com/a/b/pull/7",
                "repository_url": "https://api.github.com/repos/a/b",
                "pull_request": {"merged_at": "2026-12-02T00:00:00Z"}}]})))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    for (token, log, says) in [
        ("", false, "needs a token"),
        ("token", true, "GraphQL failed"),
    ] {
        let runtime = runtime(&workspace, &server, token);
        let outcome = call(
            &runtime,
            "ghGetHistoryItem",
            json!({"operation":"pullRequest","owner":"a","repo":"b","number":7,"sections":["stats"]}),
        )
        .await
        .expect("row");
        let said = outcome.structured_content.to_string();
        assert!(
            said.contains(&format!(
                "totalCommentsCount and botEntries unread ({says})"
            )),
            "{said}"
        );
        // No `closedBy` is not "no pull request closes this".
        let issue = json!({"operation":"issue","owner":"a","repo":"b","number":6});
        let outcome = call(&runtime, "ghGetHistoryItem", issue)
            .await
            .expect("row");
        let said = outcome.structured_content.to_string();
        assert!(
            said.contains(&format!("closedBy and stateEvents unread ({says})")),
            "{said}"
        );
        let search = r#""operation":"pullRequest","keywords":["6"]"#;
        assert!(said.contains(search), "{said}");
        let picked = json!({"operation":"pullRequest","owner":"a","repo":"b","keywords":["x"],
            "fields":["number","baseRef","mergeCommitSha"]});
        let outcome = call(&runtime, "ghSearchHistory", picked)
            .await
            .expect("row");
        let said = outcome.structured_content.to_string();
        for field in ["baseRef", "mergeCommitSha"] {
            assert!(
                said.contains(&format!("{field} unread ({says})")),
                "{field}: {said}"
            );
        }
        let outcome = call(
            &runtime,
            "ghGetHistoryItem",
            json!({"operation":"workflowRun","owner":"a","repo":"b","runId":5}),
        )
        .await
        .expect("row");
        let data = row_data(&outcome);
        assert_eq!(data["jobs"][0]["jobId"], 12, "{data}");
        assert_eq!(data["jobs"][0]["next"]["log"].is_object(), log, "{data}");
        runtime.close().await;
    }
}
