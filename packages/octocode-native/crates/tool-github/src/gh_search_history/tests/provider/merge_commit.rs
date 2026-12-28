//! A merged pull request's merge commit (`mergeCommitSha`): no search item
//! or REST listing names it (REST 2026-03-10 dropped `merge_commit_sha`), so
//! a page whose `fields` pick names it reads each row's `mergeCommit` in the
//! page's one GraphQL request (2026-12-05 GitHub truth audit, item 11: a
//! pull-request row could not return its merge commit).
use super::*;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn mount_search(server: &MockServer) {
    let item = |number: u64, node: &str, merged: Option<&str>| {
        json!({"number": number, "node_id": node, "title": format!("pr {number}"),
            "state": "closed", "user": {"login": "dev"}, "comments": 3,
            "created_at": "2024-01-01T00:00:00Z", "updated_at": "2024-02-01T00:00:00Z",
            "pull_request": {"merged_at": merged}})
    };
    mount_json(
        server,
        "/api/v3/search/issues",
        200,
        json!({"total_count": 2, "incomplete_results": false,
            "items": [item(1, "PR_a", Some("2024-03-01T00:00:00Z")), item(2, "PR_b", None)]}),
    )
    .await;
}

async fn mount_nodes(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"nodes": [
                {"id": "PR_a", "mergeCommit": {"oid": "a".repeat(40)}},
                {"id": "PR_b", "mergeCommit": null}
            ]}})),
        )
        .mount(server)
        .await;
}

async fn search(server: &MockServer, fields: Value) -> Value {
    let query = serde_json::from_value(json!({
        "operation": "pullRequest", "owner": "vitejs", "repo": "vite",
        "keywords": ["warmup"], "fields": fields
    }))
    .expect("query");
    execute(
        &one_shot_provider(server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("pull request search")
}

fn column(data: &Value, key: &str) -> Vec<Value> {
    crate::gh_search_history::lines::parse::rows(data, "pullRequests")
        .iter()
        .map(|row| row[key].clone())
        .collect()
}

/// A pick of `mergeCommitSha` states the merged row's merge commit, read in
/// one GraphQL request; an unmerged row has none.
#[tokio::test]
async fn a_pick_of_merge_commit_sha_states_the_merged_rows_merge_commit() {
    let server = MockServer::builder().start().await;
    mount_search(&server).await;
    mount_nodes(&server).await;
    let data = search(&server, json!(["mergeCommitSha"])).await;
    assert_eq!(
        column(&data, "mergeCommitSha"),
        [json!("a".repeat(40)), Value::Null],
        "{data}"
    );
    let graphql = server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .count();
    assert_eq!(graphql, 1);
}

/// Without the pick, no GraphQL request reads it and no row states it.
#[tokio::test]
async fn no_pick_reads_no_merge_commit() {
    let server = MockServer::builder().start().await;
    mount_search(&server).await;
    mount_nodes(&server).await;
    let data = search(&server, json!(["title"])).await;
    assert!(
        column(&data, "mergeCommitSha").iter().all(Value::is_null),
        "{data}"
    );
}

/// A REST listing item carries `merge_commit_sha` for every state: GitHub's
/// test merge on an open or unmerged closed pull request, the commit that
/// landed only on a merged one. A row never states the test merge, whichever
/// API version sends it, and a pick still reads the merged row's from GraphQL.
#[tokio::test]
async fn a_listing_never_states_the_test_merge_of_an_unmerged_pull_request() {
    let server = MockServer::builder().start().await;
    let item = |number: u64, node: &str, state: &str, merged: Option<&str>| {
        json!({"number": number, "node_id": node, "title": format!("pr {number}"),
            "state": state, "user": {"login": "dev"},
            "created_at": "2024-01-01T00:00:00Z", "updated_at": "2024-02-01T00:00:00Z",
            "merged_at": merged, "base": {"ref": "main"},
            "merge_commit_sha": "f".repeat(40)})
    };
    mount_json(
        &server,
        "/api/v3/repos/vitejs/vite/pulls",
        200,
        json!([
            item(1, "PR_open", "open", None),
            item(2, "PR_merged", "closed", Some("2024-03-01T00:00:00Z")),
            item(3, "PR_closed", "closed", None)
        ]),
    )
    .await;
    mount_nodes_for(&server, ["PR_open", "PR_merged", "PR_closed"]).await;
    for fields in [json!([]), json!(["mergeCommitSha"])] {
        let query = serde_json::from_value(json!({
            "operation": "pullRequest", "owner": "vitejs", "repo": "vite",
            "fields": fields
        }))
        .expect("query");
        let data = execute(
            &one_shot_provider(&server),
            &query,
            &default_context(),
            &Passthrough,
        )
        .await
        .expect("pull request listing");
        let stated = column(&data, "mergeCommitSha");
        assert!(
            !stated.iter().any(|sha| sha == &json!("f".repeat(40))),
            "{fields}: {data}"
        );
        if fields.as_array().is_some_and(|picked| !picked.is_empty()) {
            assert_eq!(
                stated,
                [Value::Null, json!("a".repeat(40)), Value::Null],
                "{data}"
            );
        }
    }
}

/// GraphQL answers for the nodes named: only the merged one has a merge commit.
async fn mount_nodes_for(server: &MockServer, ids: [&str; 3]) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"nodes": [
                {"id": ids[0], "mergeCommit": null},
                {"id": ids[1], "mergeCommit": {"oid": "a".repeat(40)}},
                {"id": ids[2], "mergeCommit": null}
            ]}})),
        )
        .mount(server)
        .await;
}

/// GitHub's `mergeCommit` names the test merge on a pull request merged
/// before April 2016; the same request reads the merged event, whose commit
/// is the one that landed. Neither known: the row states no commit.
#[tokio::test]
async fn an_old_merged_row_states_the_commit_of_its_merged_event() {
    let (landed, test_merge) = ("a".repeat(40), "f".repeat(40));
    for (event, stated) in [
        (json!({"oid": landed}), json!(landed)),
        (Value::Null, Value::Null),
    ] {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/search/issues",
            200,
            json!({"total_count": 1, "incomplete_results": false, "items": [
                {"number": 1, "node_id": "PR_a", "title": "old", "state": "closed",
                    "user": {"login": "dev"}, "created_at": "2013-01-01T00:00:00Z",
                    "pull_request": {"merged_at": "2013-01-24T01:06:40Z"}}]}),
        )
        .await;
        mount_json_post(
            &server,
            json!({"data": {"nodes": [{"id": "PR_a", "mergeCommit": {"oid": test_merge},
                "mergedEvent": {"nodes": [{"commit": event}]}}]}}),
        )
        .await;
        let data = search(&server, json!(["mergeCommitSha"])).await;
        assert_eq!(column(&data, "mergeCommitSha"), [stated], "{data}");
        assert!(!data.to_string().contains(&test_merge), "{data}");
    }
}

async fn mount_json_post(server: &MockServer, answer: Value) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .expect(1)
        .mount(server)
        .await;
}
