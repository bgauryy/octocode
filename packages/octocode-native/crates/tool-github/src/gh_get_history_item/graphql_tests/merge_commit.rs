//! `mergeCommitSha` is the commit that landed. GitHub's own field
//! (`merge_commit_sha`, GraphQL's `mergeCommit`) still names the last test
//! merge, a commit of no branch, on pull requests merged before April 2016
//! (2026-12-17: 45 of 45 sampled in requests, flask and cargo); the pull
//! request's merged event names the commit that landed on every one.
use super::*;

const LANDED: &str = "3333333333333333333333333333333333333333";
const TEST_MERGE: &str = "4444444444444444444444444444444444444444";
const BEFORE: &str = "2013-01-24T01:06:40Z";
const AFTER: &str = "2024-01-24T01:06:40Z";

fn row(sections: &Value) -> Value {
    let mut row = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7});
    if !sections.is_null() {
        row["sections"] = sections.clone();
    }
    row
}

/// The REST pull request `a/b#7`, merged at `merged`, whose field names
/// `field`.
async fn mount_merged_rest_pr(server: &MockServer, merged: &str, field: &str) {
    mount_json(
        server,
        "/api/v3/repos/a/b/pulls/7",
        200,
        json!({
            "number": 7, "title": "Fix parser", "state": "closed", "body": "Fixes the parser.",
            "user": {"login": "bob"}, "labels": [], "draft": false,
            "base": {"ref": "main", "sha": BASE}, "head": {"ref": "feat", "sha": HEAD},
            "created_at": "2013-01-01T00:00:00Z", "merged_at": merged, "closed_at": merged,
            "merge_commit_sha": field, "comments": 1, "review_comments": 0, "commits": 1,
            "changed_files": 3, "additions": 3, "deletions": 0
        }),
    )
    .await;
}

fn event(name: &str, commit: Option<&str>) -> Value {
    json!({"event": name, "commit_id": commit, "created_at": BEFORE})
}

async fn mount_events(server: &MockServer, status: u16, answer: Value) {
    mount_json(server, "/api/v3/repos/a/b/issues/7/events", status, answer).await;
}

async fn event_reads(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|request| request.url.path().ends_with("/issues/7/events"))
        .count()
}

/// GraphQL serves the merged event in the read's one request.
#[tokio::test]
async fn a_graphql_read_states_the_commit_of_the_merged_event_at_no_extra_request() {
    for (merged, field, landed, stated) in [
        (BEFORE, TEST_MERGE, Some(LANDED), Some(LANDED)),
        (AFTER, LANDED, Some(LANDED), Some(LANDED)),
        // An event without its commit leaves the field, where it can be trusted.
        (AFTER, LANDED, None, Some(LANDED)),
        (BEFORE, TEST_MERGE, None, None),
    ] {
        let server = MockServer::builder().start().await;
        let commit = landed.map(|oid| json!({"oid": oid}));
        mount_graphql(
            &server,
            graphql_pr(json!({
                "state": "MERGED", "mergedAt": merged, "mergeCommit": {"oid": field},
                "mergedEvent": {"nodes": [{"commit": commit}]},
                "commits": {"pageInfo": {"hasNextPage": false}, "nodes": []}
            })),
        )
        .await;
        let out = read(&server, row(&json!(["commits"]))).await;
        let pr = &out.data["pullRequests"][0];
        assert_eq!(
            pr.get("mergeCommitSha").and_then(Value::as_str),
            stated,
            "{merged} {landed:?}: {pr}"
        );
        let requests = server.received_requests().await.expect("requests");
        assert_eq!(requests.len(), 1, "{merged} {landed:?}");
        let sent: Value = serde_json::from_slice(&requests[0].body).expect("GraphQL request");
        assert!(
            sent["query"]
                .as_str()
                .is_some_and(|document| document.contains("MERGED_EVENT")),
            "{sent}"
        );
    }
}

/// REST names no event beside the pull request, so a pull merged before the
/// field was right reads it; a later one keeps the field and costs nothing.
#[tokio::test]
async fn a_rest_read_asks_for_the_merged_event_only_where_the_field_is_wrong() {
    for (merged, field, reads) in [(BEFORE, TEST_MERGE, 1), (AFTER, LANDED, 0)] {
        let server = MockServer::builder().start().await;
        mount_merged_rest_pr(&server, merged, field).await;
        mount_events(
            &server,
            200,
            json!([
                event("referenced", Some(TEST_MERGE)),
                event("merged", Some(LANDED)),
                event("closed", Some(LANDED)),
            ]),
        )
        .await;
        let out = read(&server, row(&Value::Null)).await;
        let pr = &out.data["pullRequests"][0];
        assert_eq!(pr["mergeCommitSha"], LANDED, "{merged}: {pr}");
        assert_eq!(event_reads(&server).await, reads, "{merged}");
    }
}

/// A merged event past the first page of events is read on to.
#[tokio::test]
async fn the_merged_event_is_found_on_a_later_page_of_events() {
    let server = MockServer::builder().start().await;
    mount_merged_rest_pr(&server, BEFORE, TEST_MERGE).await;
    let events = "/api/v3/repos/a/b/issues/7/events";
    Mock::given(method("GET"))
        .and(path(events))
        .and(wiremock::matchers::query_param("page", "2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([event("merged", Some(LANDED))])),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(events))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "link",
                    format!(
                        "<{}{events}?per_page=100&page=2>; rel=\"next\"",
                        server.uri()
                    )
                    .as_str(),
                )
                .set_body_json(json!([event("labeled", None)])),
        )
        .mount(&server)
        .await;
    let out = read(&server, row(&Value::Null)).await;
    assert_eq!(
        out.data["pullRequests"][0]["mergeCommitSha"], LANDED,
        "{}",
        out.data
    );
}

/// An event that could not be read leaves no commit on the row: the test
/// merge is wrong evidence. The row says the commit is unread.
#[tokio::test]
async fn an_unread_merged_event_states_no_test_merge_and_says_so() {
    for (status, answer) in [
        (500, json!({"message": "boom"})),
        (200, json!([event("merged", None)])),
        (200, json!([])),
    ] {
        let server = MockServer::builder().start().await;
        mount_merged_rest_pr(&server, BEFORE, TEST_MERGE).await;
        mount_events(&server, status, answer.clone()).await;
        let out = read(&server, row(&Value::Null)).await;
        let pr = &out.data["pullRequests"][0];
        assert!(pr.get("mergeCommitSha").is_none(), "{answer}: {pr}");
        assert!(!out.data.to_string().contains(TEST_MERGE), "{}", out.data);
        let warnings = out.data["warnings"].to_string();
        assert!(warnings.contains("mergeCommitSha"), "{answer}: {warnings}");
    }
}

/// A `stats` read takes the event from the GraphQL read that counts its
/// comments: no request of its own.
#[tokio::test]
async fn a_stats_read_takes_the_merged_event_from_its_counts() {
    let server = MockServer::builder().start().await;
    mount_merged_rest_pr(&server, BEFORE, TEST_MERGE).await;
    mount_events(&server, 200, json!([event("merged", Some(LANDED))])).await;
    mount_graphql(
        &server,
        json!({"data": {"repository": {"pullRequest": {
            "totalCommentsCount": 1,
            "mergedEvent": {"nodes": [{"commit": {"oid": LANDED}}]}
        }}}}),
    )
    .await;
    let out = read(&server, row(&json!(["stats"]))).await;
    assert_eq!(
        out.data["pullRequests"][0]["mergeCommitSha"], LANDED,
        "{}",
        out.data
    );
    assert_eq!(event_reads(&server).await, 0);
}
