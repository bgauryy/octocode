//! The repository and path a search or listing is scoped to: missing, renamed or empty, and refused keywords.
use super::*;
use octocode_test_support::json_fixture;

mod empty;

/// Commit rows are an index of headlines: the commit read targets the
/// first sha and takes any other row's sha; the rows already name them,
/// so the read carries no second list.
/// GitHub answers a search scoped to a missing or hidden repository with
/// a 422 "cannot be searched": that is `notFound`, not invalid input.
#[tokio::test]
async fn search_of_a_missing_repository_is_not_found() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    // The owner's login exists: only the repository is missing.
    wiremock::Mock::given(wiremock::matchers::path_regex("/users/[^/]+$"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"login": "owner"})),
        )
        .mount(&server)
        .await;
    let unsearchable = json_fixture(
        r#"{
            "message": "Validation Failed",
            "errors": [
                {
                    "message": "The listed users and repositories cannot be searched either because the resources do not exist or you do not have permission to view them.",
                    "resource": "Search",
                    "field": "q",
                    "code": "invalid"
                }
            ]
        }"#,
    );
    for route in ["/api/v3/search/issues", "/api/v3/search/commits"] {
        mount_json(&server, route, 422, unsearchable.clone()).await;
    }
    let provider = one_shot_provider(&server);
    for row in [
        json_fixture(
            r#"{
                "operation": "pullRequest",
                "owner": "o",
                "repo": "missing",
                "keywords": ["fix"]
            }"#,
        ),
        json_fixture(
            r#"{
                "operation": "commit",
                "owner": "o",
                "repo": "missing",
                "keywords": ["fix"]
            }"#,
        ),
    ] {
        let query = serde_json::from_value(row.clone()).expect("query");
        let failure =
            crate::gh_search_history::execute(&provider, query, &default_context(), &Passthrough)
                .await
                .expect_err("missing repository");
        assert_eq!(
            failure.error.kind,
            ProviderErrorKind::NotFound,
            "{row}: {failure:?}"
        );
        // The recovery is the repository's spelling, not a history filter:
        // the shared leads, labelled by the shared hint.
        assert_eq!(
            failure.hints,
            [crate::gh_shared::REPOSITORY_SEARCH_HINT.to_owned()],
            "{row}"
        );
        let next = *failure.calls.expect("a recovery lead");
        assert_eq!(
            next,
            crate::gh_shared::repository_recovery(Some("o"), "missing"),
            "{row}"
        );
    }
}

/// GitHub search does not follow renames, but a search that finds rows
/// needs no rename lookup: the `/repos` request runs only when the search
/// comes back empty, and then the search re-runs against the new name.
#[tokio::test]
async fn rename_lookup_runs_only_when_the_search_finds_nothing() {
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path, query_param},
    };
    let row = json_fixture(
        r#"{
            "number": 7,
            "title": "Fix",
            "state": "open",
            "user": {"login": "dev"}
        }"#,
    );
    let found = MockServer::builder().start().await;
    mount_json(
        &found,
        "/api/v3/search/issues",
        200,
        json!({"total_count": 1, "incomplete_results": false, "items": [row.clone()]}),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"default_branch": "main", "full_name": "o/r"}"#,
        )))
        .expect(0)
        .mount(&found)
        .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "pullRequest",
            "owner": "o",
            "repo": "r",
            "keywords": ["fix"]
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&found),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("search");
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&data, "pullRequests", 0)["number"],
        7,
        "{data}"
    );

    let renamed = MockServer::builder().start().await;
    for (scope, items) in [("old/r", json!([])), ("new/r", json!([row]))] {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/issues"))
            .and(query_param("q", format!("fix is:pr repo:{scope}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": items.as_array().map_or(0, Vec::len),
                "incomplete_results": false, "items": items
            })))
            .mount(&renamed)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/old/r"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"default_branch": "main", "full_name": "new/r"}"#,
        )))
        .expect(1)
        .mount(&renamed)
        .await;
    let query = serde_json::from_value(json_fixture(
        r#"{
            "operation": "pullRequest",
            "owner": "old",
            "repo": "r",
            "keywords": ["fix"]
        }"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&renamed),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("renamed search");
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&data, "pullRequests", 0)["number"],
        7,
        "{data}"
    );
    // A static notice: the response says it once, not on every row.
    assert_eq!(
        data[octocode_runtime_base::contracts::envelope::NOTICES][0],
        crate::gh_shared::renamed_warning("old", "r", &("new".into(), "r".into())),
        "one shared rename wording: {data}"
    );
    // The row is read under the canonical name: it states it.
    assert_eq!(
        (
            &crate::gh_search_history::lines::parse::row(&data, "pullRequests", 0)["owner"],
            &crate::gh_search_history::lines::parse::row(&data, "pullRequests", 0)["repo"]
        ),
        (&json!("new"), &json!("r")),
        "{data}"
    );
}

/// A commit listing's bare 404 at a `ref` leads to the refs listing (the
/// one repair); without a ref the repository did not resolve, and a search
/// for its name is the repair.
#[tokio::test]
async fn a_missing_listing_scope_names_its_repair() {
    use wiremock::MockServer;

    let server = MockServer::builder().start().await;
    // The owner's login exists: only the repository is missing.
    wiremock::Mock::given(wiremock::matchers::path_regex("/users/[^/]+$"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"login": "owner"})),
        )
        .mount(&server)
        .await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/commits",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let provider = one_shot_provider(&server);
    let at_ref: GhSearchHistoryQuery = serde_json::from_value(json_fixture(
        r#"{
            "operation": "commit",
            "owner": "o",
            "repo": "r",
            "ref": "nope"
        }"#,
    ))
    .expect("query");
    let failure =
        crate::gh_search_history::execute(&provider, at_ref, &default_context(), &Passthrough)
            .await
            .expect_err("missing ref");
    assert!(failure.message.contains("\"nope\""), "{failure:?}");
    let next = *failure.calls.expect("refs lead");
    assert_eq!(next["viewRefs"]["tool"], "ghStructure", "{next}");
    assert_eq!(
        next["viewRefs"]["input"]["queries"][0]["operation"], "refs",
        "{next}"
    );

    let plain: GhSearchHistoryQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "commit", "owner": "o", "repo": "r"}"#,
    ))
    .expect("query");
    let failure =
        crate::gh_search_history::execute(&provider, plain, &default_context(), &Passthrough)
            .await
            .expect_err("missing repository");
    assert!(failure.message.contains("o/r"), "{failure:?}");
    // The recovery is the repository's spelling, not a history filter.
    let next = *failure.calls.expect("a repository search");
    assert_eq!(
        next["findRepository"]["input"]["queries"][0]["keywords"],
        json_fixture(r#"["r"]"#),
        "{next}"
    );
}

/// A commit listing of a renamed repository (GitHub answers the old name
/// with a redirect) warns once and continues under the canonical name, as
/// the pull-request search does.
#[tokio::test]
async fn a_commit_listing_of_a_renamed_repository_names_the_canonical_repository() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/old/r/commits"))
        .respond_with(ResponseTemplate::new(301).insert_header(
            "location",
            format!(
                "{}/api/v3/repositories/1/commits?per_page=1&page=1",
                server.uri()
            ),
        ))
        .mount(&server)
        .await;
    let next = format!(
        "{}/api/v3/repositories/1/commits?per_page=1&page=2",
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/api/v3/repositories/1/commits"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("link", format!("<{next}>; rel=\"next\"").as_str())
                .set_body_json(json_fixture(
                    r#"[
                        {
                            "sha": "aaa",
                            "commit": {
                                "message": "Fix",
                                "committer": {"date": "2026-01-01T00:00:00Z"}
                            }
                        }
                    ]"#,
                )),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/old/r"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"default_branch": "main", "full_name": "new/r"}"#,
        )))
        .expect(1)
        .mount(&server)
        .await;
    let query: GhSearchHistoryQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "commit", "owner": "old", "repo": "r"}"#,
    ))
    .expect("query");
    let data = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect("renamed listing");
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&data, "commits", 0)["commitSha"],
        "aaa",
        "{data}"
    );
    assert_eq!(
        data[octocode_runtime_base::contracts::envelope::NOTICES],
        json!([crate::gh_shared::renamed_warning(
            "old",
            "r",
            &("new".into(), "r".into())
        )]),
        "{data}"
    );
    let next = &data["next"]["nextPage"]["input"]["queries"][0];
    assert_eq!(
        (&next["owner"], &next["repo"]),
        (&json!("new"), &json!("r")),
        "{data}"
    );
}

/// Alternatives alone and exclusions are one classic search.
#[tokio::test]
async fn alternatives_and_exclusions_are_one_search() {
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for (operation, endpoint, scope) in [
        ("issue", "issues", "is:issue repo:o/r"),
        ("commit", "commits", "repo:o/r"),
    ] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/search/{endpoint}")))
            .and(query_param(
                "q",
                format!(r#"unicode OR "look ahead" NOT windows {scope}"#),
            ))
            .and(query_param_is_missing("advanced_search"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!({"total_count": 0, "incomplete_results": false, "items": []}),
                ),
            )
            .expect(1)
            .mount(&server)
            .await;
        let query =
            serde_json::from_value(json!({"operation": operation, "owner": "o", "repo": "r",
            "keywords": ["unicode OR look ahead", "NOT windows"]}))
            .expect("query");
        execute(
            &one_shot_provider(&server),
            &query,
            &default_context(),
            &Passthrough,
        )
        .await
        .expect("searched");
    }
}

/// Alternatives beside another keyword are one advanced issue search, whose
/// group holds its own `in:`; a commit search and an Enterprise Server have
/// no such form and refuse with the searches that ask it.
#[test]
fn alternatives_beside_a_keyword_ask_the_advanced_issue_search() {
    use octocode_github::Deployment;
    let of = |operation: &str, filters: Value| -> HistorySearch {
        let mut row = json!({"operation": operation, "owner": "o", "repo": "r",
            "keywords": ["regex", "unicode OR pcre2"]});
        if !filters.is_null() {
            row["filters"] = filters;
        }
        search(&serde_json::from_value(row).expect("query")).expect("search")
    };
    let asked = |search: &HistorySearch| {
        let built = query::build_query(search, Deployment::Cloud).expect("built");
        assert!(built.advanced);
        built.terms
    };
    assert_eq!(
        asked(&of("pullRequest", Value::Null)),
        "regex (unicode OR pcre2) is:pr repo:o/r"
    );
    assert_eq!(
        asked(&of("issue", json!({"matchIn": ["title"]}))),
        "regex (in:title unicode OR in:title pcre2) in:title is:issue repo:o/r"
    );
    for (operation, deployment) in [("commit", Deployment::Cloud), ("issue", Deployment::Server)] {
        let refusal =
            query::keyword_form(&of(operation, Value::Null), deployment).expect_err("refused");
        assert_eq!(
            refusal.searches,
            [["regex", "unicode"], ["regex", "pcre2"]],
            "{operation}"
        );
    }
}

/// The refusal runs as it stands: one batch, each row a whole search.
#[tokio::test]
async fn a_refused_combination_hands_over_its_searches() {
    let server = wiremock::MockServer::builder().start().await;
    let query: GhSearchHistoryQuery = serde_json::from_value(json!({"operation": "commit",
        "owner": "o", "repo": "r", "keywords": ["fix", "unicode OR pcre2"],
        "filters": {"author": "ada"}}))
    .expect("query");
    let failure = super::super::super::execute(
        &one_shot_provider(&server),
        query,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect_err("refused");
    let batch = &failure.calls.expect("repair")["repair"]["input"]["queries"];
    assert_eq!(batch[0]["keywords"], json!(["fix", "unicode"]), "{batch}");
    assert_eq!(batch[1]["keywords"], json!(["fix", "pcre2"]), "{batch}");
    assert_eq!(batch[1]["filters"]["author"], "ada", "{batch}");
    assert!(
        server
            .received_requests()
            .await
            .expect("requests")
            .is_empty(),
        "refused before any request"
    );
}

/// `-word` is a flag as often as an exclusion: it stays text, and a search
/// with other keywords says how to exclude.
#[test]
fn a_dashed_keyword_is_text_and_says_so() {
    let of = |keywords: Value| -> HistorySearch {
        search(
            &serde_json::from_value(json!({"operation": "issue", "owner": "o", "repo": "r",
                "keywords": keywords}))
            .expect("query"),
        )
        .expect("search")
    };
    let flag = of(json!(["-Zbuild-std"]));
    assert_eq!(query::dash_note(&flag), None);
    let beside = of(json!(["unicode", "-pcre2"]));
    let note = query::dash_note(&beside).expect("noted");
    assert!(note.contains("`NOT pcre2`"), "{note}");
}

/// A repository that turned pull requests or issues off lists none: the
/// pull request listing answers 404 and a search no rows. The answer is an
/// empty page that says why, not a missing repository or an empty filter.
#[tokio::test]
async fn a_repository_with_pull_requests_or_issues_turned_off_answers_empty_saying_so() {
    let server = wiremock::MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r",
        200,
        json!({"full_name": "o/r", "default_branch": "main",
            "has_pull_requests": false, "has_issues": false}),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls",
        404,
        json!({"message": "Not Found"}),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/search/issues",
        200,
        json!({"total_count": 0, "incomplete_results": false, "items": []}),
    )
    .await;
    let provider = one_shot_provider(&server);
    for (row, rows, what) in [
        (
            json!({"operation": "pullRequest", "owner": "o", "repo": "r"}),
            "pullRequests",
            "Pull requests",
        ),
        (
            json!({"operation": "pullRequest", "owner": "o", "repo": "r", "keywords": ["fix"]}),
            "pullRequests",
            "Pull requests",
        ),
        (
            json!({"operation": "issue", "owner": "o", "repo": "r"}),
            "issues",
            "Issues",
        ),
    ] {
        let query = serde_json::from_value(row.clone()).expect("query");
        let data = execute(&provider, &query, &default_context(), &Passthrough)
            .await
            .unwrap_or_else(|error| panic!("{row}: {error:?}"));
        assert_eq!(data["status"], "empty", "{row}: {data}");
        assert_eq!(data[rows], json!([]), "{row}: {data}");
        let warnings = data["warnings"].to_string();
        assert!(
            warnings.contains(&format!("{what} are turned off in o/r")),
            "{row}: {data}"
        );
        assert!(data.get("related").is_none(), "no broader search: {data}");
    }
}
