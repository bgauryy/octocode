//! Issue closing references and review comments read beside the GraphQL read.
use super::*;
use octocode_test_support::json_fixture;

/// An issue's first window states the pull request that closed it from the
/// GraphQL closing read; a later window asks for nothing of it.
#[tokio::test]
async fn an_issue_states_its_closing_pull_request_on_its_first_window() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/issues/42",
        200,
        json!({"number": 42, "title": "t", "state": "closed", "body": "x".repeat(30_000),
            "user": {"login": "amy"}, "labels": [], "comments": 0,
            "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-02T00:00:00Z"}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("nodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "data": {
                    "repository": {
                        "issue": {
                            "timelineItems": {
                                "totalCount": 1,
                                "nodes": [
                                    {
                                        "__typename": "ClosedEvent",
                                        "createdAt": "2026-01-02T00:00:01Z",
                                        "closer": {
                                            "__typename": "PullRequest",
                                            "number": 6,
                                            "state": "MERGED",
                                            "mergedAt": "2026-01-02T00:00:00Z"
                                        }
                                    }
                                ]
                            },
                            "closedByPullRequestsReferences": {
                                "totalCount": 2,
                                "pageInfo": {"hasNextPage": false},
                                "nodes": [
                                    {"number": 5, "state": "CLOSED", "mergedAt": null},
                                    {
                                        "number": 6,
                                        "state": "MERGED",
                                        "mergedAt": "2026-01-02T00:00:00Z"
                                    }
                                ]
                            }
                        }
                    }
                }
            }"#,
        )))
        .expect(1)
        .mount(&server)
        .await;
    // A later window lists no `closedBy`: it spends no GraphQL request.
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let issue = |offset: u64| json!({"operation":"issue","owner":"a","repo":"b","number":42,"offset":offset});
    let first = read(&server, issue(0)).await;
    assert_eq!(
        first.data.pointer("/issues/0/closedBy"),
        Some(&json_fixture(
            r#"[
                {
                    "number": 6,
                    "state": "merged",
                    "mergedAt": "2026-01-02T00:00:00Z"
                }
            ]"#
        )),
        "{}",
        first.data
    );
    let linked = octocode_runtime_base::test_support::checks::related_call(
        &first.data,
        "ghGetHistoryItem",
        |input| input["queries"][0]["operation"] == "pullRequest",
    );
    assert_eq!(linked["input"]["queries"][0]["number"], 6);
    let later = read(&server, issue(12_000)).await;
    assert_eq!(
        later.data.pointer("/issues/0/closedBy"),
        None,
        "{}",
        later.data
    );
}

/// A closing pull request in another repository is named there: its
/// `closedBy` row states its `owner`/`repo` (a bare number would read as the
/// issue's repository), and a fix lead to it reads that repository. A linked
/// one in the issue's repository, spelled in any case, stays a bare number.
#[tokio::test]
async fn a_closing_pull_request_in_another_repository_names_it() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/issues/42",
        200,
        json_fixture(
            r#"{
                "number": 42,
                "title": "t",
                "state": "closed",
                "body": "b",
                "user": {"login": "amy"},
                "labels": [],
                "comments": 0,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-02T00:00:00Z"
            }"#,
        ),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("nameWithOwner"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "data": {
                    "repository": {
                        "issue": {
                            "timelineItems": {
                                "totalCount": 1,
                                "nodes": [
                                    {
                                        "__typename": "ClosedEvent",
                                        "createdAt": "2026-01-01T00:00:01Z",
                                        "closer": {
                                            "__typename": "PullRequest",
                                            "number": 740,
                                            "state": "MERGED",
                                            "mergedAt": "2026-01-01T00:00:00Z",
                                            "repository": {"nameWithOwner": "other/elsewhere"}
                                        }
                                    }
                                ]
                            },
                            "closedByPullRequestsReferences": {
                                "totalCount": 2,
                                "pageInfo": {"hasNextPage": false},
                                "nodes": [
                                    {
                                        "number": 740,
                                        "state": "MERGED",
                                        "mergedAt": "2026-01-01T00:00:00Z",
                                        "repository": {"nameWithOwner": "other/elsewhere"}
                                    },
                                    {
                                        "number": 6,
                                        "state": "MERGED",
                                        "mergedAt": "2026-01-02T00:00:00Z",
                                        "repository": {"nameWithOwner": "A/B"}
                                    }
                                ]
                            }
                        }
                    }
                }
            }"#,
        )))
        .expect(1)
        .mount(&server)
        .await;
    let out = read(
        &server,
        json_fixture(
            r#"{
                "operation": "issue",
                "owner": "a",
                "repo": "b",
                "number": 42
            }"#,
        ),
    )
    .await;
    assert_eq!(
        out.data.pointer("/issues/0/closedBy"),
        Some(&json_fixture(
            r#"[
                {
                    "number": 740,
                    "owner": "other",
                    "repo": "elsewhere",
                    "state": "merged",
                    "mergedAt": "2026-01-01T00:00:00Z"
                }
            ]"#
        )),
        "{}",
        out.data
    );
    let warned = out.data["warnings"].to_string();
    assert!(warned.contains(" #6 (merged"), "{warned}");
    let fix = octocode_runtime_base::test_support::checks::related_call(
        &out.data,
        "ghGetHistoryItem",
        |input| input["queries"][0]["operation"] == "pullRequest",
    );
    let read = &fix["input"]["queries"][0];
    assert_eq!(
        (&read["owner"], &read["repo"], &read["number"]),
        (&json!("other"), &json!("elsewhere"), &json!(740)),
        "{}",
        out.data
    );
}

/// Review comments are REST-only: their first batch is requested beside
/// the GraphQL read, not after its answer.
#[tokio::test]
async fn review_comments_load_beside_the_graphql_read() {
    let server = MockServer::builder().start().await;
    let delay = std::time::Duration::from_millis(400);
    let graphql = Delayed::new(
        delay,
        ResponseTemplate::new(200).set_body_json(graphql_pr(json_fixture(
            r#"{
                "commentsConn": {"pageInfo": {"hasNextPage": false}, "nodes": []},
                "commits": {"pageInfo": {"hasNextPage": false}, "nodes": []}
            }"#,
        ))),
    );
    let graphql_arrivals = graphql.arrivals.clone();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql)
        .mount(&server)
        .await;
    let inline = Delayed::new(
        std::time::Duration::ZERO,
        ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"[
                {
                    "id": 5,
                    "user": {"login": "amy"},
                    "body": "nit",
                    "path": "src/a.rs",
                    "created_at": "2026-01-01T00:00:00Z",
                    "html_url": "https://x"
                }
            ]"#,
        )),
    );
    let inline_arrivals = inline.arrivals.clone();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/7/comments"))
        .respond_with(inline)
        .mount(&server)
        .await;
    let out = read(
        &server,
        json_fixture(
            r#"{
                "operation": "pullRequest",
                "owner": "a",
                "repo": "b",
                "number": 7,
                "sections": ["comments", "commits", "reviewComments"]
            }"#,
        ),
    )
    .await;
    let pr = &out.data["pullRequests"][0];
    assert!(pr.get("reviewComments").is_some(), "{pr}");
    let (graphql_at, inline_at) = (graphql_arrivals.times(), inline_arrivals.times());
    assert_eq!((graphql_at.len(), inline_at.len()), (1, 1), "{pr}");
    assert!(
        inline_at[0] < graphql_at[0] + delay,
        "review comments waited {:?} for the GraphQL answer",
        inline_at[0].duration_since(graphql_at[0])
    );
}

/// Every closing reference is read, page by page from its cursor: the
/// issue lists all of them and reports no bound.
#[tokio::test]
async fn every_closing_reference_is_read_on_from_its_cursor() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/issues/42",
        200,
        json_fixture(
            r#"{
                "number": 42,
                "title": "t",
                "state": "closed",
                "body": "b",
                "user": {"login": "amy"},
                "labels": [],
                "comments": 0,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-02T00:00:00Z"
            }"#,
        ),
    )
    .await;
    let nodes = |range: std::ops::Range<u64>| {
        range
            .map(|number| json!({"number": number, "state": "MERGED", "mergedAt": "2026-01-02T00:00:00Z"}))
            .collect::<Vec<_>>()
    };
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":\"r1\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 130, "pageInfo": {"hasNextPage": false, "endCursor": "r2"},
                "nodes": nodes(101..131)}}}
        }})))
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 130, "pageInfo": {"hasNextPage": true, "endCursor": "r1"},
                "nodes": nodes(1..101)}}}
        }})))
        .expect(1)
        .with_priority(2)
        .mount(&server)
        .await;
    let out = read(
        &server,
        json_fixture(
            r#"{
                "operation": "issue",
                "owner": "a",
                "repo": "b",
                "number": 42
            }"#,
        ),
    )
    .await;
    let warned = out.data["warnings"].to_string();
    for number in 1..131 {
        assert!(warned.contains(&format!("#{number} (")), "{warned}");
    }
    assert!(out.data.get("terminalLimit").is_none(), "{}", out.data);
}

/// GraphQL counts no inline review comment: when the first page does not
/// hold them all, page 1 states their whole count from the REST pull request.
#[tokio::test]
async fn a_long_review_comment_list_is_counted_on_page_one() {
    let server = MockServer::builder().start().await;
    mount_graphql(
        &server,
        graphql_pr(json_fixture(
            r#"{"commentsConn": {"pageInfo": {"hasNextPage": false}, "nodes": []}}"#,
        )),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 7, "title": "Fix parser", "state": "open", "user": {"login": "bob"},
            "base": {"ref": "main", "sha": BASE}, "head": {"ref": "feat", "sha": HEAD},
            "comments": 0, "review_comments": 142, "commits": 1, "changed_files": 3
        })))
        .mount(&server)
        .await;
    let batch = (0..100)
        .map(|i| {
            json!({"id": i + 1, "user": {"login": "amy"}, "body": format!("nit {i}"),
            "path": "src/a.rs", "line": 1, "commit_id": HEAD,
            "created_at": "2026-01-01T00:00:00Z"})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/7/comments"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(batch)
                .insert_header(
                    "Link",
                    format!(
                        "<{}/api/v3/repos/a/b/pulls/7/comments?per_page=100&page=2>; rel=\"next\"",
                        server.uri()
                    ),
                ),
        )
        .mount(&server)
        .await;
    let out = read(
        &server,
        json_fixture(
            r#"{"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7,
                "sections": ["comments", "reviewComments"]}"#,
        ),
    )
    .await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(pr["reviewCommentsCount"], 142, "{pr}");
}

/// The issue `a/b#42` beside the closing read GitHub answers for it.
async fn mount_issue_closing(server: &MockServer, state: &str, events: &Value, linked: &Value) {
    let count = |nodes: &Value| nodes.as_array().map_or(0, Vec::len);
    mount_json(
        server,
        "/api/v3/repos/a/b/issues/42",
        200,
        json!({"number": 42, "title": "t", "state": state, "body": "b",
            "user": {"login": "amy"}, "labels": [], "comments": 0,
            "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-02T00:00:00Z",
            "closed_at": (state == "closed").then_some("2026-01-02T00:00:00Z")}),
    )
    .await;
    mount_graphql(
        server,
        json!({"data": {"repository": {"issue": {
            "timelineItems": {"totalCount": count(events), "nodes": events},
            "closedByPullRequestsReferences": {"totalCount": count(linked),
                "pageInfo": {"hasNextPage": false}, "nodes": linked}
        }}}}),
    )
    .await;
}

fn closed_event(actor: Value, closer: Value) -> Value {
    json!({"__typename": "ClosedEvent", "createdAt": "2026-01-02T00:00:00Z",
        "stateReason": "COMPLETED", "actor": actor, "closer": closer})
}

fn person(login: &str) -> Value {
    json!({"login": login, "__typename": "User"})
}

fn pull(number: u64, state: &str) -> Value {
    let merged = (state == "MERGED").then_some("2026-01-03T00:00:00Z");
    json!({"__typename": "PullRequest", "number": number, "state": state, "mergedAt": merged,
        "repository": {"nameWithOwner": "a/b"}})
}

async fn read_issue(server: &MockServer) -> Value {
    let data = read(
        server,
        json!({"operation": "issue", "owner": "a", "repo": "b", "number": 42}),
    )
    .await
    .data;
    octocode_runtime_base::test_support::validate_sealed(
        "ghGetHistoryItem",
        &json!({"results": [octocode_runtime_base::response::rows::result_row(0, data.clone(), None)]}),
    )
    .expect("the issue satisfies the output contract");
    data
}

/// A pull request linked to an issue is not what closed it (vitejs/vite#23670:
/// a person closed it as a duplicate, minutes before the linked one merged):
/// `closedBy` names only the closer of GitHub's last close. Where that close
/// names none, the row says who closed it, and the linked pull request is
/// told apart, kept and led to.
#[tokio::test]
async fn a_linked_pull_request_is_not_presented_as_the_closer() {
    let by_hand = closed_event(person("sapphi"), Value::Null);
    let by_pull = closed_event(person("merger"), pull(6, "MERGED"));
    for (events, linked, closer, apart) in [
        (json!([by_hand]), json!([pull(5, "MERGED")]), None, vec![5]),
        (
            json!([by_pull]),
            json!([pull(5, "MERGED"), pull(6, "MERGED")]),
            Some(6),
            vec![5],
        ),
        // The closer need not be among the linked ones.
        (json!([by_pull]), json!([]), Some(6), vec![]),
    ] {
        let server = MockServer::builder().start().await;
        mount_issue_closing(&server, "closed", &events, &linked).await;
        let data = read_issue(&server).await;
        let issue = &data["issues"][0];
        let closers = issue["closedBy"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| row["number"].as_u64())
            .collect::<Vec<_>>();
        assert_eq!(closers, Vec::from_iter(closer.map(Some)), "{data}");
        let warnings = data["warnings"].to_string();
        for number in apart {
            assert!(warnings.contains(&format!("#{number}")), "{data}");
        }
        match closer {
            Some(closer) => {
                assert!(issue.get("stateEvents").is_none(), "{data}");
                assert!(!warnings.contains(&format!("#{closer}")), "{data}");
            }
            None => assert_eq!(issue["stateEvents"][0]["by"], "sapphi", "{data}"),
        }
        let lead = octocode_runtime_base::test_support::checks::related_call(
            &data,
            "ghGetHistoryItem",
            |input| input["queries"][0]["operation"] == "pullRequest",
        );
        assert_eq!(
            lead["input"]["queries"][0]["number"],
            closer.unwrap_or(5),
            "{data}"
        );
    }
}

/// An open issue has no closer, whatever is linked to it or closed it before.
#[tokio::test]
async fn an_open_issue_states_no_closer_and_names_its_linked_pull_requests() {
    let server = MockServer::builder().start().await;
    let events = json!([
        closed_event(person("merger"), pull(6, "MERGED")),
        {"__typename": "ReopenedEvent", "createdAt": "2026-01-04T00:00:00Z", "actor": person("amy")}
    ]);
    mount_issue_closing(
        &server,
        "open",
        &events,
        &json!([pull(6, "MERGED"), pull(7, "OPEN")]),
    )
    .await;
    let data = read_issue(&server).await;
    let issue = &data["issues"][0];
    assert!(issue.get("closedBy").is_none(), "{data}");
    assert_eq!(
        issue["stateEvents"].as_array().map(Vec::len),
        Some(2),
        "{data}"
    );
    let warnings = data["warnings"].to_string();
    assert!(
        warnings.contains("#6") && warnings.contains("#7"),
        "{warnings}"
    );
}

/// A bot that closes an issue is named as REST and every other row name it.
#[tokio::test]
async fn a_bot_that_closed_an_issue_keeps_its_suffix() {
    let server = MockServer::builder().start().await;
    let bot = json!({"login": "stale", "__typename": "Bot"});
    mount_issue_closing(
        &server,
        "closed",
        &json!([closed_event(bot, Value::Null)]),
        &json!([]),
    )
    .await;
    let data = read_issue(&server).await;
    assert_eq!(
        data["issues"][0]["stateEvents"][0]["by"], "stale[bot]",
        "{data}"
    );
}

/// If `closedByPullRequestsReferences` returns a repeated `endCursor` (either
/// immediately or in a multi-step cycle) or an empty one while `hasNextPage`
/// stays `true`, the walk stops without appending the repeated page's nodes,
/// keeps earlier pages, and discloses the bounded total.
#[tokio::test]
async fn closing_reference_walk_stops_when_end_cursor_repeats_or_is_empty() {
    let issue_rest = json!({
        "number": 42,
        "title": "t",
        "state": "closed",
        "body": "b",
        "user": {"login": "amy"},
        "labels": [],
        "comments": 0,
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-02T00:00:00Z"
    });
    let nodes = |range: std::ops::Range<u64>| {
        range
            .map(|number| json!({"number": number, "state": "MERGED", "mergedAt": "2026-01-02T00:00:00Z"}))
            .collect::<Vec<_>>()
    };

    // Case 1: page 2 repeats page 1 (same `#201` node, same `"c1"` cursor) —
    // stop after 2 GraphQL requests without appending the duplicate `#201`,
    // and disclose 1-of-5 read.
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/issues/42",
        200,
        issue_rest.clone(),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":\"c1\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 5,
                "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
                "nodes": nodes(201..202)
            }}}
        }})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":null"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 5,
                "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
                "nodes": nodes(201..202)
            }}}
        }})))
        .expect(1)
        .with_priority(2)
        .mount(&server)
        .await;

    let out = read(
        &server,
        json!({"operation": "issue", "owner": "a", "repo": "b", "number": 42}),
    )
    .await;
    let graphql_calls = server
        .received_requests()
        .await
        .expect("requests")
        .into_iter()
        .filter(|req| req.url.path() == "/api/graphql")
        .count();
    assert_eq!(graphql_calls, 2, "must not resend stagnant endCursor c1");
    let warned = out.data["warnings"].to_string();
    assert_eq!(
        warned.matches("#201 (").count(),
        1,
        "repeated page must not duplicate #201: {warned}"
    );
    assert_eq!(out.data["terminalLimit"], true, "{}", out.data);
    assert_eq!(
        out.data["partialReasons"],
        json!(["closingReferenceLimit"]),
        "{}",
        out.data
    );
    assert!(
        warned.contains("1 of 5 pull requests linked to this issue were read"),
        "{}",
        out.data
    );

    // Case 2: 2-step cursor cycle `"c1" -> "c2" -> "c1"` — stop after 3 GraphQL
    // requests without appending page 3's repeated nodes, keeping `#1..=#4` once each.
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/issues/42",
        200,
        issue_rest.clone(),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":\"c2\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 10,
                "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
                "nodes": nodes(1..3)
            }}}
        }})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":\"c1\""))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 10,
                "pageInfo": {"hasNextPage": true, "endCursor": "c2"},
                "nodes": nodes(3..5)
            }}}
        }})))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":null"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 10,
                "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
                "nodes": nodes(1..3)
            }}}
        }})))
        .expect(1)
        .with_priority(3)
        .mount(&server)
        .await;

    let out = read(
        &server,
        json!({"operation": "issue", "owner": "a", "repo": "b", "number": 42}),
    )
    .await;
    let graphql_calls = server
        .received_requests()
        .await
        .expect("requests")
        .into_iter()
        .filter(|req| req.url.path() == "/api/graphql")
        .count();
    assert_eq!(
        graphql_calls, 3,
        "must stop on 2-step cursor cycle c1->c2->c1"
    );
    let warned = out.data["warnings"].to_string();
    for number in 1..5 {
        assert_eq!(
            warned.matches(&format!("#{number} (")).count(),
            1,
            "#{number} must appear once: {warned}"
        );
    }
    assert_eq!(out.data["terminalLimit"], true, "{}", out.data);
    assert_eq!(
        out.data["partialReasons"],
        json!(["closingReferenceLimit"]),
        "{}",
        out.data
    );
    assert!(
        warned.contains("4 of 10 pull requests linked to this issue were read"),
        "{}",
        out.data
    );

    // Case 3: page 1 returns empty `endCursor: ""` with `hasNextPage: true` — stop after 1 request.
    let server = MockServer::builder().start().await;
    mount_json(&server, "/api/v3/repos/a/b/issues/42", 200, issue_rest).await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("\"after\":null"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "repository": {"issue": {"closedByPullRequestsReferences": {
                "totalCount": 250,
                "pageInfo": {"hasNextPage": true, "endCursor": ""},
                "nodes": nodes(1..101)
            }}}
        }})))
        .expect(1)
        .mount(&server)
        .await;

    let out = read(
        &server,
        json!({"operation": "issue", "owner": "a", "repo": "b", "number": 42}),
    )
    .await;
    let graphql_calls = server
        .received_requests()
        .await
        .expect("requests")
        .into_iter()
        .filter(|req| req.url.path() == "/api/graphql")
        .count();
    assert_eq!(graphql_calls, 1, "must not follow empty endCursor");
    assert_eq!(out.data["terminalLimit"], true, "{}", out.data);
    assert_eq!(
        out.data["partialReasons"],
        json!(["closingReferenceLimit"]),
        "{}",
        out.data
    );
    assert!(
        out.data["warnings"]
            .to_string()
            .contains("100 of 250 pull requests linked to this issue were read"),
        "{}",
        out.data
    );
}
