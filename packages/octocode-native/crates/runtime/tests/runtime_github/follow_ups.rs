//! The one request a repository search's page asks after its search: counts,
//! from GitHub's GraphQL API, which spend none of the few repository searches
//! a minute allows.
use crate::support::{Workspace, call, row_data, row_status};
use octocode_test_support::json_fixture;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A capped search whose rows lack its `language` filter's language asks one
/// follow-up, the search's counts with and without the filter (is the
/// language known?): never a second repository search, and nothing for its
/// split. The page states both facts.
#[tokio::test]
async fn a_capped_search_asks_its_language_counts_in_one_request() {
    const MATCHED: usize = 2_500;
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": MATCHED,
            "incomplete_results": false,
            "items": [{
                "full_name": "a/router", "name": "router",
                "html_url": "https://github.com/a/router", "default_branch": "main",
                "created_at": null, "updated_at": null, "pushed_at": null,
                "language": "Rust", "homepage": null, "license": null
            }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "p0": {"repositoryCount": MATCHED}, "p1": {"repositoryCount": MATCHED}
        }})))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let outcome = call(
        &runtime,
        "ghSearchRepo",
        json_fixture(
            r#"{"operation": "search", "keywords": ["router"], "filters": {"language": "klingon"}, "limit": 1}"#,
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    let data = row_data(&outcome);
    assert!(data["next"]["split"].is_object(), "{data}");
    assert!(data["warnings"].to_string().contains("`klingon`"), "{data}");
    let sent = server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .map(|request| format!("{} {}", request.method, request.url.path()))
        .collect::<Vec<_>>();
    assert_eq!(
        sent,
        ["GET /api/v3/search/repositories", "POST /api/graphql"]
    );
    runtime.close().await;
}
