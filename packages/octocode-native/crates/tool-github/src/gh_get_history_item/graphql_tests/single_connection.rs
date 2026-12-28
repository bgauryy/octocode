//! A single PR connection also avoids a separate REST metadata read.
use super::*;
use octocode_test_support::json_fixture;

#[tokio::test]
async fn one_requested_connection_and_its_header_use_one_graphql_request() {
    for (section, connection) in [
        (
            "files",
            json_fixture(
                r#"{
                    "changedFiles": 1,
                    "files": {
                        "pageInfo": {"hasNextPage": false},
                        "nodes": [
                            {
                                "path": "src/a.rs",
                                "additions": 1,
                                "deletions": 0,
                                "changeType": "ADDED"
                            }
                        ]
                    }
                }"#,
            ),
        ),
        (
            "comments",
            json_fixture(
                r#"{
                    "commentsConn": {
                        "pageInfo": {"hasNextPage": false},
                        "nodes": [
                            {
                                "databaseId": 11,
                                "author": {"login": "amy", "__typename": "User"},
                                "body": "Looks good.",
                                "createdAt": "2026-01-01T00:00:00Z",
                                "url": "https://x"
                            }
                        ]
                    }
                }"#,
            ),
        ),
        (
            "reviews",
            json!({"reviews":{
                "pageInfo":{"hasNextPage":false}, "nodes":[
                    {"databaseId":12,"author":{"login":"amy"},"state":"APPROVED",
                     "body":"Reviewed.","submittedAt":"2026-01-01T00:00:00Z","commit":{"oid":HEAD}}
                ]
            }}),
        ),
        (
            "commits",
            json!({"commits":{
                "pageInfo":{"hasNextPage":false}, "nodes":[{"commit":{
                    "oid":HEAD,"message":"Fix parser","messageHeadline":"Fix parser",
                    "authoredDate":"2026-01-01T00:00:00Z","committedDate":"2026-01-01T00:00:00Z",
                    "author":{"name":"Amy","user":{"login":"amy"}}
                }}]
            }}),
        ),
    ] {
        let server = MockServer::builder().start().await;
        let mut answer = graphql_pr(connection);
        answer["data"]["repository"]["pullRequest"]
            .as_object_mut()
            .unwrap()
            .remove("labels");
        mount_graphql(&server, answer).await;
        let out = read(
            &server,
            json!({
                "operation":"pullRequest", "owner":"a", "repo":"b", "number":7,
                "sections":[section]
            }),
        )
        .await;
        let pr = &out.data["pullRequests"][0];
        assert_eq!(pr["headCommitSha"], HEAD, "{section}: {pr}");
        assert_eq!(pr["baseCommitSha"], BASE, "{section}: {pr}");
        assert_eq!(
            pr[section].as_array().map(Vec::len),
            Some(1),
            "{section}: {pr}"
        );
        let requests = server.received_requests().await.expect("recorded requests");
        assert_eq!(requests.len(), 1, "{section}: {requests:?}");
        assert_eq!(requests[0].url.path(), "/api/graphql", "{section}");
        let sent: Value = serde_json::from_slice(&requests[0].body).expect("GraphQL request");
        assert!(
            !sent["query"].as_str().unwrap().contains("labels("),
            "{sent}"
        );
        assert!(sent["variables"].get("labels").is_none(), "{sent}");
        let document = sent["query"].as_str().expect("document");
        for needed in [
            "number",
            "title",
            "state",
            "author { login __typename }",
            "baseRefOid",
            "headRefOid",
            "mergedAt",
            "mergeCommit { oid }",
        ] {
            assert!(
                document.contains(needed),
                "{section} lost {needed}: {document}"
            );
        }
        for (field, requested) in [
            ("changedFiles", "files"),
            ("comments { totalCount }", "comments"),
            ("commitsCount:", "commits"),
        ] {
            assert_eq!(
                document.contains(field),
                section == requested,
                "{section}: {document}"
            );
        }
        for unused in [
            "reviewThreads",
            "mergedBy",
            "isDraft",
            "baseRefName",
            "headRefName",
            "closedAt",
        ] {
            assert!(
                !document.contains(unused),
                "{section} sent {unused}: {document}"
            );
        }
    }
}

#[tokio::test]
async fn mixed_review_path_checks_the_inline_total_before_claiming_no_match() {
    let server = MockServer::builder().start().await;
    mount_graphql(
        &server,
        graphql_pr(json!({"changedFiles":1, "files":{
            "pageInfo":{"hasNextPage":false},
            "nodes":[{"path":"src/a.rs","additions":1,"deletions":0,"changeType":"ADDED"}]
        }})),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/pulls/7",
        200,
        json!({"number":7,"title":"Fix parser","state":"open","user":{"login":"bob"},
            "head":{"sha":HEAD},"base":{"sha":BASE},"changed_files":1,"review_comments":2}),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/pulls/7/files",
        200,
        json!([changed("src/a.rs")]),
    )
    .await;
    // The provider stops a comment early. The missing comment might match.
    mount_json(
        &server,
        "/api/v3/repos/a/b/pulls/7/comments",
        200,
        json!([{"id":1,"path":"src/b.rs","body":"Other file","user":{"login":"amy"}}]),
    )
    .await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"a","repo":"b","number":7,
               "sections":["files","reviewComments"],"reviewPath":"src/a.rs"}),
    )
    .await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(pr["reviewComments"], json!([]));
    assert_eq!(out.data["isPartial"], true, "{}", out.data);
    assert_eq!(pr["reviewCommentsCount"], 2);
    assert_eq!(
        pr["sectionPagination"]["reviewComments"]["countScope"],
        "partial"
    );
}
