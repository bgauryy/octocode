//! Run listings against a mock GitHub API.
use crate::gh_shared::GhFailure;
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use octocode_github::GitHubProvider;
use octocode_runtime_base::security::scan::Passthrough;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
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
        "workflow": "ci.yml", "limit": 2, "ref": "main",
        "filters": {"status": "failure"}});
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
    // The branch asked for is the request's, not restated per run.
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
    for key in ["workflow", "ref", "filters", "limit"] {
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

/// A listing by commit asks GitHub for that commit's runs, and each run names
/// the branch it ran on: one call answers a commit and its branches.
#[tokio::test]
async fn a_commit_ref_lists_that_commits_runs_naming_their_branch() {
    let commit = "3E85C6C148fdce38a99ceeb9d2780dc7b03b4a4f";
    let server = MockServer::start().await;
    let mut other = run(2);
    other["head_branch"] = json!("release");
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs"))
        .and(query_param("head_sha", commit))
        .and(query_param_is_missing("branch"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"total_count": 2, "workflow_runs": [run(1), other]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let data = search(
        &one_shot_provider(&server),
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "ref": commit}),
    )
    .await
    .expect("listing");
    let rows = crate::gh_search_history::lines::parse::rows(&data, "workflowRuns");
    assert_eq!(
        rows.iter().map(|row| &row["headRef"]).collect::<Vec<_>>(),
        ["main", "release"]
    );
    assert!(
        rows.iter().all(|row| row.get("headCommitSha").is_none()),
        "the request states the commit: {data}"
    );
}

/// A shortened commit id is no branch: read as one it would list no run, a
/// false zero. Its commit is resolved once, the rows state the full id, and
/// the next page asks for it by that id.
#[tokio::test]
async fn a_shortened_commit_lists_its_commits_runs() {
    let full = "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f";
    let server = MockServer::start().await;
    let runs = |total: usize, rows: Vec<Value>| {
        ResponseTemplate::new(200)
            .set_body_json(json!({"total_count": total, "workflow_runs": rows}))
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs"))
        .and(query_param("branch", "3E85C6C"))
        .respond_with(runs(0, Vec::new()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/commits/3E85C6C"))
        .respond_with(ResponseTemplate::new(200).set_body_string(full))
        .expect(1)
        .mount(&server)
        .await;
    for (page, id) in [("1", 1), ("2", 2)] {
        let link = format!(
            "<{}/api/v3/repositories/1/actions/runs?page=2>; rel=\"next\"",
            server.uri()
        );
        let mut response = runs(2, vec![run(id)]);
        if page == "1" {
            response = response.insert_header("link", link);
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/actions/runs"))
            .and(query_param("head_sha", full))
            .and(query_param("page", page))
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    let first = search(
        &provider,
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "limit": 1, "ref": "3E85C6C"}),
    )
    .await
    .expect("page 1");
    let rows = crate::gh_search_history::lines::parse::rows(&first, "workflowRuns");
    assert_eq!(
        (&rows[0]["runId"], &rows[0]["headCommitSha"]),
        (&json!(1), &json!(full))
    );
    let said = first["warnings"][0].as_str().expect("the reading is said");
    assert!(said.contains("3E85C6C") && said.contains(full), "{said}");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(next["ref"], full, "{first}");
    let second = search(&provider, next).await.expect("page 2");
    let rows = crate::gh_search_history::lines::parse::rows(&second, "workflowRuns");
    assert_eq!(rows[0]["runId"], 2);
    assert!(second.get("warnings").is_none(), "{second}");
}

/// Hexadecimal text shorter than GitHub shortens an id to is a name (`2026`,
/// `cafe`): it is never resolved to whichever commit starts so, and the empty
/// listing says how a commit is named.
#[tokio::test]
async fn a_short_hex_name_is_never_read_as_a_commit() {
    for name in ["2026", "cafe", "facade"] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/actions/runs"))
            .and(query_param("branch", name))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"total_count": 0, "workflow_runs": []})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/o/r/commits/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{name:0<40}")))
            .expect(0)
            .mount(&server)
            .await;
        let data = search(
            &one_shot_provider(&server),
            json!({"operation": "workflowRun", "owner": "o", "repo": "r", "ref": name}),
        )
        .await
        .expect("listing");
        assert_eq!(data["status"], "empty", "{data}");
        let said = data["warnings"][0].as_str().expect("the reading is said");
        let shortest = super::SHORTEST_COMMIT.to_string();
        assert!(said.contains(name) && said.contains(&shortest), "{said}");
    }
}

/// Hexadecimal text that names a branch (or nothing) lists what GitHub lists
/// for it: the branch's head commit is not the one asked for.
#[tokio::test]
async fn a_branch_spelled_in_hex_is_not_read_as_a_commit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs"))
        .and(query_param("branch", "defaced"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"total_count": 0, "workflow_runs": []})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/commits/defaced"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f"),
        )
        .mount(&server)
        .await;
    let data = search(
        &one_shot_provider(&server),
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "ref": "defaced"}),
    )
    .await
    .expect("listing");
    assert_eq!(data["status"], "empty", "{data}");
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
    assert!(data.get("hints").is_none(), "nothing narrowed it: {data}");
    // A release's runs are often listed under the branch that started them.
    let data = search(
        &one_shot_provider(&server),
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "ref": "v2.60.0"}),
    )
    .await
    .expect("listing");
    assert_eq!(data["status"], "empty");
    let hint = data["hints"].to_string();
    assert!(hint.contains("v2.60.0") && hint.contains("ref"), "{data}");
}
