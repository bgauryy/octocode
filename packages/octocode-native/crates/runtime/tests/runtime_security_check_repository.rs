//! securityCheck `repository` through the runtime's real GitHub reader, against
//! a fake GitHub at the HTTP boundary: what each answer GitHub gives reads as.

use crate::support::{Workspace, call, row_data};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repository(full_name: &str) -> Value {
    json!({
        "full_name": full_name, "name": full_name.split('/').nth(1), "default_branch": "main",
        "html_url": format!("https://github.com/{full_name}"),
        "stargazers_count": 5000, "forks_count": 10, "archived": false, "fork": false,
        "pushed_at": "2999-01-01T00:00:00Z",
    })
}

/// One `securityCheck` repository row against `server`, as the row's data.
async fn read(server: &MockServer, repo: &str) -> Value {
    let (owner, name) = repo.split_once('/').expect("owner/name");
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("OCTOCODE_ENABLE_SECURITY", "true".into()),
    ]);
    let outcome = call(
        &runtime,
        "securityCheck",
        // The whole row: these tests read the repository's facts and sources.
        json!({"operation": "repository", "owner": owner, "repo": name, "view": "details"}),
    )
    .await
    .expect("securityCheck row");
    let data = row_data(&outcome).clone();
    runtime.close().await;
    data
}

async fn mount(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

fn rules(data: &Value) -> Vec<&str> {
    data["cautions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|caution| caution["rule"].as_str())
        .collect()
}

/// An empty advisory list: the repository has published none.
async fn mount_no_advisories(server: &MockServer, route: &str) {
    mount(
        server,
        route,
        ResponseTemplate::new(200).set_body_json(json!([])),
    )
    .await;
}

#[tokio::test]
async fn a_found_repository_reads_as_its_facts() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(200).set_body_json(repository("o/r")),
    )
    .await;
    mount_no_advisories(&server, "/api/v3/repos/o/r/security-advisories").await;
    let data = read(&server, "o/r").await;
    // GitHub described the repository and lists no advisory: none known.
    assert_eq!(data["sources"][0]["status"], "noneKnown", "{data}");
    assert_eq!(data["repository"]["owner"], "o", "{data}");
    assert!(rules(&data).is_empty(), "{data}");
    assert!(data.get("isPartial").is_none(), "{data}");
}

#[tokio::test]
async fn a_404_is_a_missing_repository() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
    )
    .await;
    let data = read(&server, "o/r").await;
    assert_eq!(rules(&data), ["repositoryMissing"], "{data}");
    assert_eq!(data["sources"][0]["status"], "noneKnown", "{data}");
    assert!(data.get("isPartial").is_none(), "{data}");
}

#[tokio::test]
async fn a_redirect_to_the_repository_id_is_a_moved_repository() {
    let server = MockServer::builder().start().await;
    let moved = format!("{}/api/v3/repositories/7", server.uri());
    mount(
        &server,
        "/api/v3/repos/old/name",
        ResponseTemplate::new(301).insert_header("location", moved.as_str()),
    )
    .await;
    mount(
        &server,
        "/api/v3/repositories/7",
        ResponseTemplate::new(200).set_body_json(repository("new/name")),
    )
    .await;
    // The transport follows a rename for the row, so the list is read at the
    // repository's id.
    mount_no_advisories(&server, "/api/v3/repositories/7/security-advisories").await;
    let data = read(&server, "old/name").await;
    assert_eq!(rules(&data), ["repositoryMoved"], "{data}");
    assert_eq!(data["repository"]["owner"], "new", "{data}");
    assert_eq!(data["sources"][0]["status"], "noneKnown", "{data}");
}

fn assert_source_failed(data: &Value) {
    assert_eq!(data["sources"][0]["status"], "failed", "{data}");
    // A partial page states it once: partialReasons or a floor countScope, no isPartial.
    assert!(data.get("isPartial").is_none(), "{data}");
    assert!(
        !data["partialReasons"].is_null()
            || data["pagination"]["countScope"]
                .as_str()
                .is_some_and(|scope| scope != "complete"),
        "{data}"
    );
    assert!(
        data["partialReasons"].to_string().contains("sourceFailed"),
        "{data}"
    );
    assert!(data.get("repository").is_none(), "{data}");
    assert!(data.get("cautions").is_none(), "{data}");
}

#[tokio::test]
async fn a_server_error_is_a_failed_source_never_clean() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(500).set_body_json(json_fixture(r#"{"message": "Server Error"}"#)),
    )
    .await;
    let data = read(&server, "o/r").await;
    assert_source_failed(&data);
}

#[tokio::test]
async fn a_spent_rate_limit_is_a_failed_source_never_clean() {
    let server = MockServer::builder().start().await;
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs()
        + 3600;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", reset.to_string().as_str())
            .set_body_json(json_fixture(r#"{"message": "API rate limit exceeded"}"#)),
    )
    .await;
    let data = read(&server, "o/r").await;
    assert_source_failed(&data);
    assert_eq!(data["sources"][0]["errorCode"], "rateLimited", "{data}");
}

/// A name GitHub's rules refuse is no repository: the row is refused before
/// GitHub is asked.
#[tokio::test]
async fn text_that_is_no_repository_never_reaches_github() {
    let server = MockServer::builder().start().await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("OCTOCODE_ENABLE_SECURITY", "true".into()),
    ]);
    let outcome = call(
        &runtime,
        "securityCheck",
        json_fixture(r#"{"operation": "repository", "owner": "..", "repo": "user"}"#),
    )
    .await
    .expect_err("an invalid owner is refused");
    assert_eq!(format!("{:?}", outcome.code), "InvalidInput", "{outcome:?}");
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    runtime.close().await;
}

/// GitHub's advisory pages are linked by an `after` cursor: each is asked once,
/// the second only because the first named it, and an empty last page ends the
/// walk with a finished, empty list.
#[tokio::test]
async fn advisory_pages_are_walked_once_by_their_linked_cursor() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(200).set_body_json(repository("o/r")),
    )
    .await;
    let next = format!(
        "<{}/api/v3/repositories/1/security-advisories?per_page=100&after=cursor-2>; rel=\"next\"",
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/security-advisories"))
        .and(wiremock::matchers::query_param_is_missing("after"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("link", next.as_str())
                .set_body_json(json!([])),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/security-advisories"))
        .and(wiremock::matchers::query_param("after", "cursor-2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let data = read(&server, "o/r").await;
    assert_eq!(data["advisories"], json!([]), "{data}");
    assert!(data.get("isPartial").is_none(), "{data}");
    let asked = server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path().ends_with("/security-advisories"))
        .map(|request| request.url.query().unwrap_or_default().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked
            .iter()
            .filter(|query| query.contains("after=cursor-2"))
            .count(),
        1,
        "{asked:?}"
    );
}

/// No token and the quota gone: the repository's facts stay, the advisory list
/// is absent, and the row says when GitHub answers again.
#[tokio::test]
async fn a_rate_limited_advisory_page_fails_with_its_reset_time() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(200).set_body_json(repository("o/r")),
    )
    .await;
    mount(
        &server,
        "/api/v3/repos/o/r/security-advisories",
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", "32503680000")
            .set_body_json(json_fixture(r#"{"message": "API rate limit exceeded"}"#)),
    )
    .await;
    let data = read(&server, "o/r").await;
    let source = &data["sources"][0];
    // No advisory was read: the source did not answer, though the
    // repository facts stay. Retrying before the stated reset cannot work.
    assert_eq!(source["status"], "failed", "{data}");
    assert!(data.get("retryable").is_none(), "{data}");
    assert!(data.get("next").is_none(), "{data}");
    assert_eq!(source["errorCode"], "rateLimited", "{data}");
    // The entry names what was left unread; the reset time is the rate
    // limit's, said once for the response, in warnings, never in `why`.
    assert_eq!(source["why"], "Advisories not read.", "{data}");
    assert_eq!(
        data.to_string().matches("3000-01-01").count(),
        1,
        "the reset time is said once: {data}"
    );
    assert!(
        data["warnings"].to_string().contains("3000-01-01"),
        "{data}"
    );
    assert!(data.get("advisories").is_none(), "{data}");
    assert_eq!(data["repository"]["owner"], "o", "{data}");
    assert!(
        data["partialReasons"].to_string().contains("sourceFailed"),
        "{data}"
    );
}

/// One batch mixes the repository operation, the same repository as a URL, and
/// a commit URL with a short hash: the URL reads as the operation, and the bad
/// row fails alone, before anything is sent.
#[tokio::test]
async fn a_github_url_reads_as_the_repository_operation_in_a_mixed_batch() {
    let server = MockServer::builder().start().await;
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(200).set_body_json(repository("o/r")),
    )
    .await;
    mount_no_advisories(&server, "/api/v3/repos/o/r/security-advisories").await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[
        ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
        ("OCTOCODE_ENABLE_SECURITY", "true".into()),
    ]);
    let outcome = call(
        &runtime,
        "securityCheck",
        json_fixture(
            r#"{
                "queries": [
                    {"operation": "repository", "owner": "o", "repo": "r"},
                    {
                        "operation": "url",
                        "url": "https://github.com/o/r/tree/main"
                    },
                    {
                        "operation": "url",
                        "url": "https://github.com/o/r/commit/4f0b76e"
                    }
                ]
            }"#,
        ),
    )
    .await
    .expect("securityCheck rows");
    let rows = outcome.structured_content["results"]
        .as_array()
        .expect("rows");
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[0]["data"], rows[1]["data"], "{rows:?}");
    assert_eq!(rows[2]["status"], "error", "{rows:?}");
    assert!(rows[2].to_string().contains("full 40 or 64"), "{rows:?}");
    runtime.close().await;
}

/// A public repository's Scorecard through the real transport: deps.dev is
/// asked once, at the project key GitHub's own spelling percent-encodes, and
/// every check it publishes is on the details row; the summary keeps those
/// that failed (scored 0 to 9, under Scorecard's best), an inconclusive one
/// (-1) staying the details view's. A private repository is never named to
/// deps.dev.
#[tokio::test]
async fn a_public_repository_s_scorecard_is_deps_dev_s_record_through_the_transport() {
    let server = MockServer::builder().start().await;
    let public = |full_name: &str, visibility: &str| {
        let mut repo = repository(full_name);
        repo["private"] = json!(visibility != "public");
        repo["visibility"] = json!(visibility);
        repo
    };
    mount(
        &server,
        "/api/v3/repos/o/r",
        ResponseTemplate::new(200).set_body_json(public("Owner/R.js", "public")),
    )
    .await;
    mount(
        &server,
        "/api/v3/repos/o/hidden",
        ResponseTemplate::new(200).set_body_json(public("o/hidden", "private")),
    )
    .await;
    for name in ["r", "hidden"] {
        mount_no_advisories(
            &server,
            &format!("/api/v3/repos/o/{name}/security-advisories"),
        )
        .await;
    }
    let checks = [("Maintained", 10), ("Code-Review", 2), ("Packaging", -1)];
    let scorecard = json!({
        "date": "2026-08-24T00:00:00Z",
        "repository": {"name": "github.com/Owner/R.js", "commit": "3fce3b5bb0236da2df6d99672afb8a719642eca7"},
        "scorecard": {"version": "v5.5.1", "commit": "d1fab88f54636ff366076edfc5c239f97b3c8e66"},
        "checks": checks.iter().map(|(name, score)| json!({
            "name": name, "score": score, "reason": format!("why {name}"),
            "documentation": {"shortDescription": "s", "url": format!("https://docs.example/{name}")},
            "details": [],
        })).collect::<Vec<_>>(),
        "overallScore": 4.7,
        "metadata": [],
    });
    let project = "/v3/projects/github.com%2FOwner%2FR.js";
    Mock::given(method("GET"))
        .and(path(project))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"scorecard": scorecard})))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime_with(
        &[
            ("GITHUB_API_URL", format!("{}/api/v3", server.uri())),
            ("OCTOCODE_ENABLE_SECURITY", "true".into()),
        ],
        octocode_runtime_base::execution::RuntimeLimits {
            deps_dev_api: octocode_test_support::kept::<str>(format!("{}/v3", server.uri())),
            ..crate::support::FIXTURE_LIMITS
        },
    );
    let row = |repo: &str, view: &str| json!({"operation": "repository", "owner": "o", "repo": repo, "view": view});
    let details = row_data(
        &call(&runtime, "securityCheck", row("r", "details"))
            .await
            .expect("details"),
    )
    .clone();
    let summary = row_data(
        &call(&runtime, "securityCheck", row("r", "summary"))
            .await
            .expect("summary"),
    )
    .clone();
    let hidden = row_data(
        &call(&runtime, "securityCheck", row("hidden", "summary"))
            .await
            .expect("hidden"),
    )
    .clone();
    runtime.close().await;
    let asked = server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|request| request.url.path().starts_with("/v3/"))
        .map(|request| request.url.path().to_owned())
        .collect::<Vec<_>>();
    // One read for the public repository: the second row that scores it reuses
    // the answer inside the disclosed reuse window. Never one for the private
    // repository.
    assert!(asked.iter().all(|asked| asked == project), "{asked:?}");
    assert_eq!(asked.len(), 1, "{asked:?}");
    let card = &details["scorecard"];
    assert_eq!(card["score"], scorecard["overallScore"], "{details}");
    assert_eq!(
        card["commitSha"], scorecard["repository"]["commit"],
        "{details}"
    );
    // Each check keyed by its Scorecard name.
    let listed = |card: &Value| {
        card["checks"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        listed(card),
        checks.map(|(name, _)| name.to_owned()),
        "{details}"
    );
    let under_best = checks
        .iter()
        .filter(|(_, score)| (0..10).contains(score))
        .map(|(name, _)| (*name).to_owned())
        .collect::<Vec<_>>();
    assert_eq!(listed(&summary["scorecard"]), under_best, "{summary}");
    assert!(hidden.get("scorecard").is_none(), "{hidden}");
    assert!(
        hidden["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| entry["source"] == "depsDev" && entry["status"] == "notCovered"),
        "{hidden}"
    );
}
