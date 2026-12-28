//! The commit a page's hit lines are read at: a ref's, resolved beside the search, or each hit's indexed one.
use super::*;
use octocode_test_support::json_fixture;

/// A ref search's commit, which its hit lines are pinned to, resolves
/// before the index search is sent: a ref that does not resolve fails the
/// row with no code search spent or waited for (2026-12-04: an invalid ref
/// waited 52 s for the code-search quota before failing).
#[tokio::test]
async fn the_ref_commit_resolves_before_the_search_is_sent() {
    let server = MockServer::builder().start().await;
    let delay = Duration::from_millis(300);
    let search = Delayed::new(
        delay,
        ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "name": "app.rs",
                        "path": "app.rs",
                        "sha": "1",
                        "html_url": "https://x",
                        "repository": {
                            "full_name": "a/b",
                            "html_url": "https://x",
                            "url": "https://x"
                        },
                        "text_matches": [
                            {
                                "fragment": "fn wrap_app() {}",
                                "matches": [{"text": "wrap_app", "indices": [3, 11]}]
                            }
                        ]
                    }
                ]
            }"#,
        )),
    );
    let commit = Delayed::new(delay, ResponseTemplate::new(200).set_body_string(SHA));
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(search.clone())
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/dev"))
        .respond_with(commit.clone())
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "app.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/app.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64","content":STANDARD.encode("fn wrap_app() {}\n")
        })))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{
            "owner": "a",
            "repo": "b",
            "ref": "dev",
            "keywords": ["wrap_app"]
        }"#,
    ))
    .expect("query");
    let context = default_context();
    let out = execute(
        &provider,
        &query,
        &context,
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    assert_eq!(out.data["files"][0]["commitSha"], SHA, "{}", out.data);
    // What the page cost is no evidence: no read count is stated.
    assert!(out.data.get("contentReads").is_none(), "{}", out.data);
    assert_eq!(
        out.data["files"][0]["matches"],
        json!([octocode_runtime_base::response::numbered::fixture_rows(
            "1\tfn wrap_app() {}"
        )])
    );
    let first = |slow: &Delayed| *slow.arrivals.times().first().expect("requested");
    let (searched, resolved) = (first(&search), first(&commit));
    assert!(
        searched >= resolved + delay,
        "the search was sent before the ref resolved: {searched:?} < {resolved:?} + {delay:?}"
    );
    assert_eq!(
        commit.arrivals.times().len(),
        1,
        "the ref resolves once a page"
    );
}

/// A ref that names no branch, tag or commit fails before any code search
/// is sent, with or without a `path`; the message says what the ref was
/// looked up as (GitHub's own says "SHA" for a branch name), and the refs
/// listing is the lead.
#[tokio::test]
async fn an_invalid_ref_fails_before_any_code_search() {
    for path_field in [None, Some("src/lib.rs")] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"total_count":0,"incomplete_results":false,"items":[]})),
            )
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/commits/no-such-branch"))
            .respond_with(
                ResponseTemplate::new(422)
                    .set_body_json(json!({"message":"No commit found for SHA: no-such-branch"})),
            )
            .mount(&server)
            .await;
        let provider = one_shot_provider(&server);
        let mut row = json!({"owner":"a","repo":"b","ref":"no-such-branch","keywords":["needle"]});
        if let Some(file) = path_field {
            row["path"] = json!(file);
        }
        let query: GhSearchCodeQuery = serde_json::from_value(row).expect("query");
        let context = default_context();
        let Err(failure) = super::super::run(
            &provider,
            &query,
            Ok(&context),
            &Passthrough,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
            None,
        )
        .await
        else {
            panic!("{path_field:?}: an invalid ref fails the row");
        };
        assert_eq!(
            failure.message, "Branch, tag, or SHA not found for a/b: \"no-such-branch\"",
            "{path_field:?}"
        );
        assert_eq!(
            failure.error.reason,
            Some(octocode_github::ProviderErrorReason::RefNotFound),
            "{path_field:?}"
        );
        let next = failure.calls.expect("the refs lead");
        assert_eq!(
            next["viewRefs"]["input"]["queries"][0]["operation"], "refs",
            "{path_field:?}: {next}"
        );
    }
}

/// A default-branch search reads each hit at the commit the index matched
/// (its `html_url`), so its lines are the text the index searched, with no
/// commit lookup; files whose index blob is the same are read once.
#[tokio::test]
async fn default_branch_lines_are_read_at_the_indexed_commit() {
    let server = MockServer::builder().start().await;
    let item = |name: &str, blob: &str| {
        json!({"name":name,"path":format!("src/{name}"),"sha":blob,
            "html_url":format!("https://github.com/a/b/blob/{SHA}/src/{name}"),
            "repository":{"full_name":"a/b","html_url":"https://x","url":"https://x"}})
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":3,"incomplete_results":false,"items":[
                item("one.rs", "b1"), item("copy.rs", "b1"), item("two.rs", "b2")
            ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("/commits/"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    for (name, body, reads) in [
        ("one.rs", "fn wrap_app() {}\n", 1),
        ("copy.rs", "fn wrap_app() {}\n", 0),
        ("two.rs", "let x = wrap_app();\n", 1),
    ] {
        octocode_test_support::mock_http::list_in_trees(&server, "a", "b", &format!("src/{name}"))
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/contents/src%2F{name}")))
            .and(wiremock::matchers::query_param("ref", SHA))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type":"file","encoding":"base64","content":STANDARD.encode(body)
            })))
            .expect(reads)
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "a", "repo": "b", "keywords": ["wrap_app"]}"#,
    ))
    .expect("query");
    let out = execute(
        &provider,
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    let data = &out.data;
    for file in data["files"].as_array().expect("files") {
        assert_eq!(file["commitSha"], SHA, "{file}");
    }
    // Each read is the mocks' `expect`; none is stated on the row.
    assert!(data.get("contentReads").is_none(), "{data}");
    let listed = data["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|file| {
            std::iter::once(file["path"].clone())
                .chain(file["alsoAt"].as_array().cloned().unwrap_or_default())
        })
        .collect::<Vec<_>>();
    assert_eq!(listed.len(), 3, "every hit is listed once: {data}");
    assert!(
        data["files"]
            .as_array()
            .expect("files")
            .iter()
            .all(|file| file.get("matches").is_some()),
        "{data}"
    );
}

/// A path-only search, or a `fields` pick without `matches`, reads no lines,
/// so it resolves no commit.
#[tokio::test]
async fn searches_without_line_reads_resolve_no_commit() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "name": "app.rs",
                        "path": "app.rs",
                        "sha": "1",
                        "html_url": "https://x",
                        "repository": {
                            "full_name": "a/b",
                            "html_url": "https://x",
                            "url": "https://x"
                        }
                    }
                ]
            }"#,
        )))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    for row in [
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["app"],
                "matchIn": ["path"]
            }"#,
        ),
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["app"],
                "fields": ["path"]
            }"#,
        ),
    ] {
        let query: GhSearchCodeQuery = serde_json::from_value(row).expect("query");
        execute(
            &provider,
            &query,
            &context,
            &Passthrough,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        )
        .await
        .expect("search");
    }
    let requests = server.received_requests().await.expect("requests");
    assert!(
        requests
            .iter()
            .all(|request| request.url.path() == "/api/v3/search/code"),
        "{:?}",
        requests.iter().map(|r| r.url.path()).collect::<Vec<_>>()
    );
}

/// A path-only page reads no lines, yet names the commit the index matched
/// (from each hit's `html_url`), so a read of a listed path can be pinned;
/// rows indexed at different commits each name theirs.
#[tokio::test]
async fn path_only_rows_name_their_indexed_commit() {
    let other = "89abcdef0123456789abcdef0123456789abcdef";
    let server = MockServer::builder().start().await;
    let item = |name: &str, sha: &str| {
        json!({"name":name,"path":name,"sha":"1",
            "html_url":format!("https://github.com/a/b/blob/{sha}/{name}"),
            "repository":{"full_name":"a/b","html_url":"https://x","url":"https://x"}})
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .and(super::Terms("app repo:a/b in:path"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":2,"incomplete_results":false,
            "items":[item("app.rs", SHA), item("app_test.rs", SHA)]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .and(super::Terms("lib repo:a/b in:path"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":2,"incomplete_results":false,
            "items":[item("lib.rs", SHA), item("lib_test.rs", other)]
        })))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    let search = |keyword: &str| -> GhSearchCodeQuery {
        serde_json::from_value(
            json!({"owner":"a","repo":"b","keywords":[keyword],"matchIn":["path"]}),
        )
        .expect("query")
    };
    let shared = execute(
        &provider,
        &search("app"),
        &context,
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    for file in shared.data["files"].as_array().expect("files") {
        assert_eq!(file["commitSha"], SHA, "{file}");
    }
    let mixed = execute(
        &provider,
        &search("lib"),
        &context,
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    assert!(mixed.data.get("commitSha").is_none(), "{}", mixed.data);
    let commits = mixed.data["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|row| {
            (
                row["path"].as_str().unwrap_or_default(),
                row["commitSha"].as_str().unwrap_or_default(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(commits["lib.rs"], SHA, "{}", mixed.data);
    assert_eq!(commits["lib_test.rs"], other, "{}", mixed.data);
}
