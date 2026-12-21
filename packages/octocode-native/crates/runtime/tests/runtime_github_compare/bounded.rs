//! Comparison sections and searches share the same automatic response limit.
use super::{BASE_SHA, HEAD_SHA};
use crate::support::{self, Workspace};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The automatic page shared by all queries in the fixture runtime.
const WINDOW: usize = support::FIXTURE_LIMITS.auto_page_chars;

fn utf16(value: &Value) -> usize {
    serde_json::to_string(value)
        .expect("serializes")
        .encode_utf16()
        .count()
}

/// A headline of about 100 chars: each commit line renders about 170.
fn headline(n: usize) -> String {
    format!("commit {n:03} {}", "explains the change ".repeat(5))
}

/// How many commits render about a page and a half.
fn commits() -> usize {
    WINDOW * 3 / 2 / 170
}

/// A comparison of `count` commits, every one listed on its first page.
async fn mount_commits(server: &MockServer, count: usize) {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/v2"))
        .respond_with(ResponseTemplate::new(200).set_body_string(HEAD_SHA))
        .mount(server)
        .await;
    let commits = (0..count)
        .map(|n| json!({"sha": format!("{n:040x}"), "commit": {"message": headline(n), "author": {"name": "a", "date": "2024-01-01T00:00:00Z"}}}))
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path_regex(format!(
            "^/api/v3/repos/a/b/compare/(v1|{BASE_SHA})\\.\\.\\.{HEAD_SHA}$"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "ahead", "ahead_by": count, "behind_by": 0, "total_commits": count,
            "permalink_url": "https://github.com/a/b/compare/a:1111111...a:2222222",
            "base_commit": {"sha": BASE_SHA}, "merge_base_commit": {"sha": BASE_SHA},
            "commits": commits, "files": []
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn requested_commits_page_without_an_explicit_budget() {
    let server = MockServer::builder().start().await;
    let count = commits();
    mount_commits(&server, count).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&support::github_api(&server));
    let query = json!({"operation": "compare", "owner": "a", "repo": "b", "baseRef": "v1", "headRef": "v2", "sections": ["commits"]});
    let walked = support::walk(
        &runtime,
        "ghGetHistoryItem",
        json!({"queries":[query]}),
        |output| {
            assert!(utf16(output) <= WINDOW);
            output["results"][0]["data"]["commits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Value::to_string)
                .collect()
        },
    )
    .await;
    assert!(walked.queries.len() > 1);
    assert_eq!(walked.rows.len(), count);
    for (i, row) in walked.rows.iter().enumerate() {
        assert!(row.contains(&headline(i)), "missing commit {i} in {row}");
    }
    runtime.close().await;
}

/// A repository search's page a page and a half long is a page of a scan:
/// it keeps the one-page rule, and walking its `next` reads every
/// repository once.
#[tokio::test]
async fn a_scan_within_two_pages_keeps_the_one_page_rule() {
    let server = MockServer::builder().start().await;
    let items = (0..10)
        .map(|index| {
            json!({
                "full_name": format!("o/r{index}"), "name": format!("r{index}"),
                "html_url": "https://x", "default_branch": "main",
                "description": format!("{index} {}", "words ".repeat(WINDOW * 3 / 2 / 10 / 6)),
            })
        })
        .collect::<Vec<_>>();
    Mock::given(path("/api/v3/search/repositories"))
        .respond_with(octocode_test_support::mock_http::SearchIndex(items))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&support::github_api(&server));
    let walked = support::walk(
        &runtime,
        "ghSearchRepo",
        json!({"queries": [{"operation": "search", "keywords": ["scan"], "limit": 10}]}),
        |output| {
            output["results"]
                .as_array()
                .into_iter()
                .flatten()
                // A repository split across pages names itself once: each
                // line read back.
                .flat_map(|row| octocode_tool_github::test_support::repository_rows(&row["data"]))
                .filter_map(|repository| repository.get("repo").map(Value::to_string))
                .collect()
        },
    )
    .await;
    assert!(walked.queries.len() > 1, "the scan pages: {walked:?}");
    assert_eq!(walked.rows.len(), 10, "every repository once: {walked:?}");
    runtime.close().await;
}
