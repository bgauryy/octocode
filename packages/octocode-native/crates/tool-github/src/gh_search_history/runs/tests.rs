//! Run listings against a mock GitHub API.
use crate::gh_shared::GhFailure;
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use octocode_github::GitHubProvider;
use octocode_runtime_base::security::scan::Passthrough;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// One ghSearchHistory row through the tool's entry point.
pub(crate) async fn search(provider: &GitHubProvider, row: Value) -> Result<Value, GhFailure> {
    crate::gh_search_history::execute(
        provider,
        serde_json::from_value(row).expect("query"),
        &default_context(),
        &Passthrough,
    )
    .await
}

fn run(id: u64) -> Value {
    json!({"id": id, "name": "ci", "path": ".github/workflows/ci.yml", "event": "push",
           "status": "completed", "conclusion": "failure", "head_branch": "main",
           "head_sha": "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f", "run_number": id,
           "run_attempt": 1, "actor": {"login": "ada"}, "created_at": "2026-12-01T00:00:00Z"})
}

/// A run listing sends each filter under GitHub's own name, states GitHub's
/// total, and its next page is the same listing one page on: page 2 shares
/// no row with page 1.
#[tokio::test]
async fn a_filtered_run_listing_pages_by_the_providers_next_page() {
    let server = MockServer::start().await;
    for (page, ids, link) in [("1", [1, 2], true), ("2", [3, 4], false)] {
        let mut response = ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 4,
            "workflow_runs": ids.iter().map(|id| run(*id)).collect::<Vec<_>>(),
        }));
        if link {
            response = response.insert_header(
                "link",
                format!(
                    "<{}/api/v3/repositories/1/actions/workflows/ci.yml/runs?page=2>; rel=\"next\"",
                    server.uri()
                ),
            );
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/actions/workflows/ci.yml/runs"))
            .and(query_param("status", "failure"))
            .and(query_param("branch", "main"))
            .and(query_param("per_page", "2"))
            .and(query_param("page", page))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    let query = json!({"operation": "workflowRun", "owner": "o", "repo": "r",
        "workflow": "ci.yml", "limit": 2,
        "filters": {"status": "failure", "headRef": "main"}});
    let first = search(&provider, query.clone()).await.expect("page 1");
    let rows = crate::gh_search_history::lines::parse::rows(&first, "workflowRuns");
    assert_eq!(rows[0]["runId"], 1);
    // Each run is one line; its workflow's name is the page's, stated once.
    assert!(first["workflowRuns"][0].is_string(), "{first}");
    assert_eq!(
        first["workflows"],
        json!({".github/workflows/ci.yml": "ci"})
    );
    assert_eq!(rows[0]["conclusion"], "failure");
    assert_eq!(rows[0]["status"], "completed");
    // The filtered branch is the request's, not restated per run.
    assert!(rows[0].get("headRef").is_none(), "{first}");
    assert_eq!(rows[0]["event"], "push", "an unfiltered value stays");
    assert_eq!(
        rows[0]["headCommitSha"],
        "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f"
    );
    assert_eq!(rows[0]["author"], "ada");
    assert!(
        rows[0].get("owner").is_none(),
        "the page states the repository once"
    );
    assert_eq!(first["owner"], "o");
    assert_eq!(first["pagination"]["total"], 4);
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(next["page"], 2, "{first}");
    for key in ["workflow", "filters", "limit"] {
        assert_eq!(next[key], query[key], "{key}");
    }
    let second = search(&provider, next).await.expect("page 2");
    let ids = |data: &Value| {
        crate::gh_search_history::lines::parse::rows(data, "workflowRuns")
            .iter()
            .map(|row| row["runId"].as_u64().expect("id"))
            .collect::<Vec<_>>()
    };
    assert_eq!([ids(&first), ids(&second)].concat(), [1, 2, 3, 4]);
    assert!(second.get("next").is_none(), "{second}");
}

/// A missing workflow is named as the request named it, never as an empty
/// listing.
#[tokio::test]
async fn a_missing_workflow_is_named() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/workflows/nope.yml/runs"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .mount(&server)
        .await;
    let failure = super::run(
        &one_shot_provider(&server).transport,
        &serde_json::from_value(
            json!({"operation": "workflowRun", "owner": "o", "repo": "r",
            "workflow": "nope.yml"}),
        )
        .expect("query"),
        &default_context(),
        &Passthrough,
    )
    .await
    .expect_err("missing");
    assert!(
        failure
            .message
            .contains("Workflow \"nope.yml\" not found in o/r"),
        "{}",
        failure.message
    );
}

/// A listing with no run is empty, and says so.
#[tokio::test]
async fn an_empty_listing_is_marked_empty() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"total_count": 0, "workflow_runs": []})),
        )
        .mount(&server)
        .await;
    let data = search(
        &one_shot_provider(&server),
        json!({"operation": "workflowRun", "owner": "o", "repo": "r"}),
    )
    .await
    .expect("listing");
    assert_eq!(data["status"], "empty");
    assert!(data.get("next").is_none());
}
