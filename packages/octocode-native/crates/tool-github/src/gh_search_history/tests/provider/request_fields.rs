//! Picked row fields and the date bounds every operation sends.
use super::*;
use octocode_test_support::json_fixture;

#[tokio::test]
async fn fields_project_listed_commits_end_to_end() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/commits",
        200,
        json_fixture(
            r#"[
                {
                    "sha": "aaa",
                    "commit": {
                        "message": "Fix cache",
                        "committer": {"date": "2026-01-01T00:00:00Z"}
                    },
                    "author": {"login": "dev"}
                }
            ]"#,
        ),
    )
    .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "commit",
            "owner": "o",
            "repo": "r",
            "fields": ["commitSha"]
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("commit listing");
    // Projection keeps the complete identity needed to read the commit: a
    // page of one repository states it once, beside the rows.
    assert_eq!(
        crate::gh_search_history::lines::parse::line_row(&data, "commits", 0),
        json_fixture(r#"{"commitSha": "aaa"}"#),
        "{data}"
    );
    assert_eq!(
        (&data["owner"], &data["repo"]),
        (&json!("o"), &json!("r")),
        "{data}"
    );
}

/// A default commit row names its author as `filters.author` takes it back
/// (the login, else the git email) from the listing that already carries
/// it: who wrote a commit needs no second request.
#[tokio::test]
async fn a_default_commit_row_names_its_author() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/commits",
        200,
        json_fixture(
            r#"[
                {
                    "sha": "aaa",
                    "commit": {
                        "message": "Fix cache",
                        "author": {"name": "Dev One", "email": "dev@example.test"},
                        "committer": {"date": "2026-01-01T00:00:00Z"}
                    },
                    "author": {"login": "dev"}
                },
                {
                    "sha": "bbb",
                    "commit": {
                        "message": "Tidy",
                        "author": {"name": "Git Name", "email": "git@example.test"},
                        "committer": {"date": "2026-01-02T00:00:00Z"}
                    }
                }
            ]"#,
        ),
    )
    .await;
    let query = serde_json::from_value(json_fixture(
        r#"{"operation": "commit", "owner": "o", "repo": "r"}"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("commit listing");
    let author = |at: usize| octocode_test_support::commit_field(&data["commits"][at], "author");
    assert_eq!(author(0), "dev", "{data}");
    assert!(!data.to_string().contains("dev@example.test"), "{data}");
    // No login: the email the author filter takes back, never the name
    // ("Git Name" is no value a filter accepts).
    assert_eq!(author(1), "git@example.test", "{data}");
}

/// A picked key no row carries (here `committer`, omitted when it repeats
/// the author) still answers, with one
/// per-call warning instead of rows that silently lack the key; the
/// warning names the keys the rows do carry.
#[tokio::test]
async fn an_absent_picked_key_is_named_once() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/commits",
        200,
        json_fixture(
            r#"[
                {
                    "sha": "aaa",
                    "commit": {
                        "message": "Fix cache",
                        "committer": {"date": "2026-01-01T00:00:00Z"}
                    },
                    "author": {"login": "dev"}
                }
            ]"#,
        ),
    )
    .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "commit",
            "owner": "o",
            "repo": "r",
            "fields": ["committer"]
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("commit listing");
    assert_eq!(
        crate::gh_search_history::lines::parse::line_row(&data, "commits", 0),
        json_fixture(r#"{"commitSha": "aaa"}"#),
        "{data}"
    );
    assert_eq!(
        data["warnings"],
        json_fixture(
            r#"[
                "No row has committer; other fields to pick: committedAt, messageHeadline, author."
            ]"#
        ),
        "{data}"
    );
}

/// `fields:["state","createdAt"]` on merged rows of a `state:"merged"`
/// search returns both keys: the pick names what the query implies, so it
/// is not dropped as implied (and no "No row has" warning fires).
#[tokio::test]
async fn picked_keys_survive_the_implied_drop() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/issues",
        200,
        json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "number": 7,
                        "title": "t",
                        "state": "closed",
                        "pull_request": {"merged_at": "2026-09-20T10:00:00Z"},
                        "user": {"login": "dev"},
                        "created_at": "2026-09-19T10:00:00Z",
                        "repository_url": "https://api.github.com/repos/o/r"
                    }
                ]
            }"#,
        ),
    )
    .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "pullRequest",
            "owner": "o",
            "repo": "r",
            "keywords": ["x"],
            "fields": ["state", "createdAt"],
            "filters": {"isMerged": true}
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("pull request search");
    assert_eq!(
        crate::gh_search_history::lines::parse::line_row(&data, "pullRequests", 0),
        json_fixture(
            r#"{
                "number": 7,
                "state": "merged",
                "createdAt": "2026-09-19T10:00:00Z"
            }"#
        ),
        "{data}"
    );
    // One repository is the page's, stated once.
    assert_eq!((&data["owner"], &data["repo"]), (&json!("o"), &json!("r")));
    assert!(data.get("warnings").is_none(), "{data}");
}

/// A count GitHub states as 0 is a value the row carries: an issue page
/// whose every row has no comments answers `commentsCount: 0` on each, with
/// no "No row has" warning, which is only for a key no row carries.
#[tokio::test]
async fn a_zero_count_is_carried_not_reported_missing() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    let issue = |number: u64| {
        json!({"number": number, "title": "t", "state": "open", "comments": 0,
            "user": {"login": "dev"}, "created_at": "2026-09-19T10:00:00Z",
            "repository_url": "https://api.github.com/repos/o/r"})
    };
    mount_json(
        &server,
        "/api/v3/search/issues",
        200,
        json!({"total_count": 2, "incomplete_results": false, "items": [issue(1), issue(2)]}),
    )
    .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "issue",
            "owner": "o",
            "repo": "r",
            "keywords": ["x"],
            "filters": {"state": "open"},
            "fields": ["commentsCount"]
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("issue search");
    for row in &crate::gh_search_history::lines::parse::rows(&data, "issues") {
        assert_eq!(row["commentsCount"], 0, "{data}");
    }
    assert!(data.get("warnings").is_none(), "{data}");
}

/// `since`/`until` reach the provider request on every operation and
/// route: PR and issue searches as a `created:` window (a PR window routes
/// a REST-listable query to search), commit search as `committer-date:`,
/// and the REST commit listing (with `path`) as `since`/`until` params,
/// a date-only `until` covering its whole day.
#[tokio::test]
async fn since_until_reach_the_request_of_every_operation() {
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path, query_param, query_param_contains},
    };

    let server = MockServer::builder().start().await;
    let empty = json_fixture(r#"{"total_count": 0, "incomplete_results": false, "items": []}"#);
    for (route, scope) in [
        ("/api/v3/search/issues", "is:pr repo:o/r"),
        ("/api/v3/search/issues", "is:issue repo:o/r"),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param_contains("q", scope))
            .and(query_param_contains(
                "q",
                "created:2026-10-01T00:00:00Z..2026-10-03T23:59:59Z",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(empty.clone()))
            .expect(1)
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v3/search/commits"))
        .and(query_param_contains(
            "q",
            "committer-date:2026-10-01T00:00:00Z..2026-10-03T23:59:59Z",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(empty.clone()))
        .expect(1)
        .mount(&server)
        .await;
    // The listing's first page, and beside it the size read of the same
    // list (one row per page), which a page that is the whole list may drop
    // unsent: both carry the window.
    for (per_page, sent) in [("50", 1..=1), ("1", 0..=1)] {
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/commits"))
            .and(query_param("since", "2026-10-01T00:00:00Z"))
            .and(query_param("until", "2026-10-03T23:59:59Z"))
            .and(query_param("path", "src"))
            .and(query_param("per_page", per_page))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(sent)
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    for row in [
        json_fixture(r#"{"operation": "pullRequest", "owner": "o", "repo": "r"}"#),
        json_fixture(r#"{"operation": "issue", "owner": "o", "repo": "r"}"#),
        json_fixture(
            r#"{
                "operation": "commit",
                "owner": "o",
                "repo": "r",
                "keywords": ["fix"]
            }"#,
        ),
        json_fixture(
            r#"{
                "operation": "commit",
                "owner": "o",
                "repo": "r",
                "path": "src"
            }"#,
        ),
    ] {
        let mut row = row;
        let range = json_fixture(
            r#"{
                "from": "2026-10-01T00:00:00Z",
                "to": "2026-10-03T23:59:59Z"
            }"#,
        );
        row["filters"] = if row["operation"] == "commit" {
            json!({"committedAt":range})
        } else {
            json!({"createdAt":range})
        };
        let query = serde_json::from_value(row.clone()).expect("query");
        let data = execute(&provider, &query, &default_context(), &Passthrough)
            .await
            .unwrap_or_else(|error| panic!("{row}: the window missed the request: {error:?}"));
        assert_eq!(data["status"], "empty", "{row}: {data}");
        // An empty window states no static note; the broadened search
        // without the window is the per-call repair.
        assert!(data.get("warnings").is_none(), "{row}: {data}");
        let broader = &octocode_runtime_base::test_support::checks::related_call(
            &data,
            "ghSearchHistory",
            |_| true,
        )["input"]["queries"];
        assert!(
            broader
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row.get("filters").is_none())),
            "{row}: {data}"
        );
    }
}

/// `fields` is scoped per operation: each operation takes its own row keys
/// (and its body/merge keys) and refuses keys that belong to another operation
/// or to `ghGetHistoryItem`.
#[test]
fn a_fields_pick_is_scoped_per_operation_and_refuses_foreign_keys() {
    let query = |operation: &str, field: &str| {
        serde_json::from_value::<octocode_contract_types::GhSearchHistoryQuery>(json!({
            "operation": operation, "owner": "o", "repo": "r", "fields": [field]
        }))
    };
    for (operation, own, foreign) in [
        ("pullRequest", "mergedAt", "messageBody"),
        ("issue", "labels", "mergedAt"),
        ("commit", "messageBody", "body"),
    ] {
        assert!(query(operation, own).is_ok(), "{operation} takes {own}");
        assert!(
            query(operation, foreign).is_err(),
            "{operation} refuses {foreign}"
        );
    }
    for operation in ["pullRequest", "issue", "commit"] {
        assert!(
            query(operation, "mergedBy").is_err(),
            "{operation} refuses mergedBy"
        );
    }
}
