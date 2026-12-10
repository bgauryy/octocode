//! A comparison whose head is a movable ref (a branch, a tag): the ref
//! resolves beside the comparison instead of before it, and the comparison
//! stands when it ended at the commit the ref resolved to.
use super::{BASE_SHA, HEAD_SHA};
use crate::support::{self, Workspace, call, row_data};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const UNPINNED: &str = "/api/v3/repos/a/b/compare/v1...v2";

/// `v2` resolves to [`HEAD_SHA`]; the comparison asked by name ends at
/// `named_head` (an abbreviated SHA, as GitHub's permalink spells it), the
/// one asked at [`HEAD_SHA`] ends there.
async fn mount(server: &MockServer, named_head: &str) {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/v2"))
        .respond_with(ResponseTemplate::new(200).set_body_string(HEAD_SHA))
        .mount(server)
        .await;
    let comparison = |head: &str| {
        json!({
            "permalink_url": format!("https://github.com/a/b/compare/a:1111111...a:{head}"),
            "status": "ahead", "ahead_by": 1, "behind_by": 0, "total_commits": 1,
            "base_commit": {"sha": BASE_SHA}, "merge_base_commit": {"sha": BASE_SHA},
            "commits": [{"sha": HEAD_SHA, "commit": {"message": "change", "author": {"name": "a", "date": "2024-01-01T00:00:00Z"}}}],
            "files": [{"filename": "src/a.rs", "status": "modified", "additions": 1, "deletions": 1, "sha": "3".repeat(40)}]
        })
    };
    Mock::given(method("GET"))
        .and(path(UNPINNED))
        .respond_with(ResponseTemplate::new(200).set_body_json(comparison(named_head)))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(pinned()))
        .respond_with(ResponseTemplate::new(200).set_body_json(comparison(&HEAD_SHA[..7])))
        .mount(server)
        .await;
}

fn pinned() -> String {
    format!("/api/v3/repos/a/b/compare/v1...{HEAD_SHA}")
}

async fn asked(server: &MockServer, route: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .count()
}

async fn compare(server: &MockServer) -> serde_json::Value {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&support::github_api(server));
    let out = call(
        &runtime,
        "ghGetHistoryItem",
        json!({"operation": "compare", "owner": "a", "repo": "b", "baseRef": "v1", "headRef": "v2"}),
    )
    .await
    .expect("compare");
    row_data(&out).clone()
}

/// The comparison asked by name ended at the commit `v2` resolved to: it is
/// that comparison, so no second one is asked at the SHA.
#[tokio::test]
async fn a_branch_head_resolves_beside_its_comparison() {
    let server = MockServer::start().await;
    mount(&server, &HEAD_SHA[..7]).await;
    let data = compare(&server).await;
    assert_eq!(data["headCommitSha"], HEAD_SHA, "{data}");
    assert_eq!(asked(&server, UNPINNED).await, 1);
    assert_eq!(asked(&server, &pinned()).await, 0);
}

/// The ref moved between the two reads: the comparison by name ended
/// elsewhere, so the one at the resolved commit answers.
#[tokio::test]
async fn a_head_that_moved_between_reads_is_compared_again_at_its_commit() {
    let server = MockServer::start().await;
    mount(&server, "9999999").await;
    let data = compare(&server).await;
    assert_eq!(data["headCommitSha"], HEAD_SHA, "{data}");
    assert_eq!(asked(&server, &pinned()).await, 1);
}
