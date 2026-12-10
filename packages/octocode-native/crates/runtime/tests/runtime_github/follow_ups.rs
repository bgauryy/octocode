//! The requests a repository search's first page asks after it: each reads
//! only that page, so they are asked side by side, not one after another.
use crate::support::{Workspace, call, row_status};
use octocode_test_support::json_fixture;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wiremock::matchers::{method, path, query_param_contains};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// How long the language check's answer takes: the split's count must be
/// asked before it arrives.
const CHECK_ANSWER: Duration = Duration::from_secs(2);

/// Answers `answer` and notes when each request arrived.
struct Noted {
    answer: ResponseTemplate,
    arrivals: Arc<Mutex<Vec<(String, Instant)>>>,
}

impl Respond for Noted {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.arrivals.lock().expect("arrivals").push((
            format!("{} {}", request.method, request.url),
            Instant::now(),
        ));
        self.answer.clone()
    }
}

/// A capped search whose rows lack its `language` filter's language asks
/// two follow-ups: the same search without the filter (is the language
/// known?) and the split's counts. Both read only the first page, so the
/// counts are asked while the check's answer is still on its way.
#[tokio::test]
async fn a_capped_search_asks_its_language_check_and_split_counts_side_by_side() {
    let server = MockServer::builder().start().await;
    let arrivals = Arc::new(Mutex::new(Vec::new()));
    let page = |total: usize| {
        json!({
            "total_count": total,
            "incomplete_results": false,
            "items": [{
                "full_name": "a/router", "name": "router",
                "html_url": "https://github.com/a/router", "default_branch": "main",
                "created_at": null, "updated_at": null, "pushed_at": null,
                "language": "Rust", "homepage": null, "license": null
            }]
        })
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param_contains("q", "language:javascript"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page(2_500)))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(Noted {
            answer: ResponseTemplate::new(200)
                .set_body_json(page(9_000))
                .set_delay(CHECK_ANSWER),
            arrivals: Arc::clone(&arrivals),
        })
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Noted {
            answer: ResponseTemplate::new(200).set_body_json(json!({"data": {}})),
            arrivals: Arc::clone(&arrivals),
        })
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let outcome = call(
        &runtime,
        "ghSearchRepo",
        json_fixture(
            r#"{"operation": "search", "keywords": ["router"], "filters": {"language": "javascript"}, "limit": 1}"#,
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
    let arrivals = arrivals.lock().expect("arrivals").clone();
    let at = |prefix: &str| {
        arrivals
            .iter()
            .find(|(request, _)| request.starts_with(prefix))
            .map(|(_, at)| *at)
            .unwrap_or_else(|| panic!("no {prefix} request: {arrivals:?}"))
    };
    let check = at("GET ");
    let counts = at("POST ");
    assert!(
        counts < check + CHECK_ANSWER,
        "the counts waited for the language check's answer: {arrivals:?}"
    );
    runtime.close().await;
}
