//! A reply bounded by its own requests that fits two automatic pages
//! arrives whole (`page_model::bounded_page`): one comparison's requested
//! commits, counted whole. A scan (a repository search) keeps the one-page
//! rule and continues through `next`.
use super::{BASE_SHA, HEAD_SHA};
use crate::support::{self, Run as _, Workspace};
use octocode_runtime_base::response::page_model::bounded_page;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The automatic page of one query in the fixture runtime.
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

/// The comparison's commits a page and a half long arrive whole in one
/// reply, without a cursor or a split row; the same commits at an explicit
/// `responseChars` of one page page as before.
#[tokio::test]
async fn one_items_requested_commits_within_two_pages_arrive_whole() {
    let server = MockServer::builder().start().await;
    let count = commits();
    mount_commits(&server, count).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&support::github_api(&server));
    let query = json!({"operation": "compare", "owner": "a", "repo": "b", "baseRef": "v1", "headRef": "v2", "sections": ["commits"]});
    let whole = runtime
        .run(
            "whole".into(),
            "ghGetHistoryItem".into(),
            json!({"queries": [query]}),
        )
        .await
        .expect("compare")
        .structured_content
        .into_value();
    assert!(whole.get("next").is_none(), "{whole}");
    let row = &whole["results"][0];
    assert!(row.get("rowPart").is_none(), "{row}");
    assert_eq!(
        row["data"]["commits"].as_array().map_or(0, Vec::len),
        count,
        "{whole}"
    );
    let chars = utf16(&whole);
    assert!(
        chars > WINDOW && chars <= bounded_page(WINDOW),
        "{chars} chars"
    );
    let paged = runtime
        .run(
            "paged".into(),
            "ghGetHistoryItem".into(),
            json!({"queries": [query], "responseChars": WINDOW}),
        )
        .await
        .expect("compare")
        .structured_content
        .into_value();
    assert!(paged.get("next").is_some(), "an explicit page: {paged}");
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
