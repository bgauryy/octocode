//! Path filters: `include` and `exclude` (the local walks' globs, relative
//! to `path`) and `testCode` (the engine's test-path rule) judge every file
//! GitHub returns; a page they thin is refilled from the search's next page
//! while search room remains, and what each left out is counted. Page 1 of
//! a walk over several pages states the count GitHub reports.
use super::*;
use crate::test_support::backed::run_code;
use octocode_runtime_base::response::result::ToolData;

/// A path-only hit of `path` in `a/b`.
fn item(path: &str) -> serde_json::Value {
    json!({"name": path.rsplit('/').next().unwrap_or(path), "path": path, "sha": "1",
           "html_url": "https://x",
           "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
}

/// A search index of `paths`, answered at any page and page size.
async fn index(server: &MockServer, paths: &[&str]) {
    octocode_test_support::mock_http::mount_search_index(
        server,
        "/api/v3/search/code",
        paths.iter().map(|path| item(path)).collect(),
    )
    .await;
}

/// The row's listed paths, sorted.
fn listed(out: &ToolData) -> Vec<String> {
    let mut paths = paths_of(out);
    paths.sort();
    paths
}

/// The `q` of every code search the server answered, in arrival order.
async fn searched(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path() == "/api/v3/search/code")
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "q")
                .map(|(_, q)| q.into_owned())
        })
        .collect()
}

/// testCode "exclude" leaves test files out by the one test-path rule; a
/// page it emptied is refilled from the next GitHub page, the walk's next
/// page starts after the last one read, and the files left out are counted.
/// The search itself leaves the root `test/` and `tests/` folders out.
#[tokio::test]
async fn test_code_exclude_refills_a_thinned_page_and_counts_what_it_left_out() {
    let server = MockServer::builder().start().await;
    index(
        &server,
        &[
            "src/a_test.go",
            "spec/b.rb",
            "src/c.go",
            "lib/d.go",
            "test/e.go",
            "src/f.go",
        ],
    )
    .await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "testCode": "exclude", "limit": 2}),
    )
    .await
    .expect("a page");
    assert_eq!(listed(&out), ["lib/d.go", "src/c.go"], "{}", out.data);
    assert_eq!(
        out.data["testCodeExcluded"],
        json!({"files": 2}),
        "{}",
        out.data
    );
    let next = next_page(&out);
    assert_eq!(
        next.page.get(),
        3,
        "the walk resumes after page 2: {}",
        out.data
    );
    let searches = searched(&server).await;
    assert_eq!(searches.len(), 2, "{searches:?}");
    for q in &searches {
        assert!(q.contains(r#"-path:"test" -path:"tests""#), "{q}");
    }
    // Page 1 of a walk over several pages states GitHub's own count.
    assert_eq!(out.data["reportedFiles"], 6, "{}", out.data);
}

/// testCode "only" keeps test files alone; nothing is sent to the search.
#[tokio::test]
async fn test_code_only_keeps_test_files() {
    let server = MockServer::builder().start().await;
    index(&server, &["src/a_test.go", "src/c.go", "__tests__/x.ts"]).await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "testCode": "only"}),
    )
    .await
    .expect("a page");
    assert_eq!(
        listed(&out),
        ["__tests__/x.ts", "src/a_test.go"],
        "{}",
        out.data
    );
    assert_eq!(
        out.data["testCodeExcluded"],
        json!({"files": 1}),
        "{}",
        out.data
    );
    assert!(
        searched(&server)
            .await
            .iter()
            .all(|q| !q.contains("-path:")),
        "only is never sent to the search"
    );
}

/// include and exclude take the local walks' globs relative to `path`: an
/// include keeps a file it matches, an exclude drops a file it or a folder
/// above it matches; the page warns how many files each left out.
#[tokio::test]
async fn include_and_exclude_globs_filter_hits_and_count_each() {
    let server = MockServer::builder().start().await;
    index(
        &server,
        &[
            "src/a.rs",
            "src/b.md",
            "lib/c.rs",
            "src/deep/d.rs",
            "src/vendor/x/e.rs",
        ],
    )
    .await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "include": ["src/**"], "exclude": ["*.md", "vendor"]}),
    )
    .await
    .expect("a page");
    assert_eq!(listed(&out), ["src/a.rs", "src/deep/d.rs"], "{}", out.data);
    let warnings = out.data["warnings"].to_string();
    assert!(
        warnings.contains("include left out 1 file") && warnings.contains("exclude 2"),
        "{}",
        out.data
    );
    assert!(out.data.get("testCodeExcluded").is_none(), "{}", out.data);
}

/// Globs read paths below `path`.
#[tokio::test]
async fn globs_are_relative_to_path() {
    let server = MockServer::builder().start().await;
    index(&server, &["src/a.rs", "src/deep/d.rs"]).await;
    let out = run_code(
        &server,
        json!({"owner": "a", "keywords": ["k"], "matchIn": ["path"], "path": "src",
               "include": ["deep/*.rs"]}),
    )
    .await
    .expect("a page");
    assert_eq!(listed(&out), ["src/deep/d.rs"], "{}", out.data);
}

/// What every include glob states is sent with the one search, so its pages
/// hold the files the globs keep.
#[tokio::test]
async fn include_globs_narrow_the_one_search() {
    let server = MockServer::builder().start().await;
    index(&server, &["src/a.rs", "src/b.go", "src/c.md"]).await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "include": ["src/**/*.rs", "src/*.go"]}),
    )
    .await
    .expect("a page");
    assert_eq!(listed(&out), ["src/a.rs", "src/b.go"], "{}", out.data);
    let searches = searched(&server).await;
    let [search] = searches.as_slice() else {
        panic!("one search: {searches:?}");
    };
    for told in ["extension:rs", "extension:go", r#"path:"src""#] {
        assert!(search.contains(told), "{told}: {search}");
    }
}

/// A glob that does not compile is refused before any search is sent.
#[tokio::test]
async fn an_invalid_glob_is_refused_before_searching() {
    let server = MockServer::builder().start().await;
    index(&server, &["src/a.rs"]).await;
    let refused = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "include": ["src/[a"]}),
    )
    .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(searched(&server).await.is_empty());
}

/// Page 1 of a walk over several pages states the count GitHub reports; a
/// later page and a search that fits one page state none.
#[tokio::test]
async fn page_one_states_the_reported_count() {
    let server = MockServer::builder().start().await;
    let paths = (0..89)
        .map(|at| format!("src/f{at}.rs"))
        .collect::<Vec<_>>();
    index(
        &server,
        &paths.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .await;
    let row = json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
                     "limit": 10});
    let first = run_code(&server, row.clone()).await.expect("page 1");
    assert_eq!(first.data["reportedFiles"], 89, "{}", first.data);
    let mut later = row.clone();
    later["page"] = json!(2);
    let second = run_code(&server, later).await.expect("page 2");
    assert!(
        second.data.get("reportedFiles").is_none(),
        "{}",
        second.data
    );
    let mut whole = row;
    whole["limit"] = json!(100);
    let one = run_code(&server, whole).await.expect("one page");
    assert!(one.data.get("reportedFiles").is_none(), "{}", one.data);
}

/// A search whose `limit` caps the page far below GitHub's `total_count`
/// states that count (`reportedFiles`) and GitHub's incomplete flag
/// (`providerIncompleteResults`), so a walk's cost can be planned.
#[tokio::test]
async fn a_limit_capped_page_states_the_total_and_the_incomplete_flag() {
    const TOTAL: u64 = 420;
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": TOTAL, "incomplete_results": true,
            "items": [item("src/a.rs"), item("src/b.rs")]
        })))
        .mount(&server)
        .await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"], "limit": 2}),
    )
    .await
    .expect("a page");
    assert_eq!(out.data["reportedFiles"], TOTAL, "{}", out.data);
    assert!(
        out.data["partialReasons"]
            .as_array()
            .expect("reasons")
            .contains(&json!("providerIncompleteResults")),
        "{}",
        out.data
    );
}

/// The index is not a source inventory. Even if it returned a candidate
/// but the caller's path filters kept none, let the caller check the same
/// scope at the resolved commit. Never fetch the tree on their behalf.
#[tokio::test]
async fn incomplete_empty_recovery_lists_the_source_scope_at_the_requested_commit() {
    use octocode_runtime_base::test_support::checks::{assert_leads_valid, related_call};
    for filtered in [false, true] {
        let server = MockServer::builder().start().await;
        let items = if filtered {
            vec![item("test/foo.rs")]
        } else {
            vec![]
        };
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count":items.len(), "incomplete_results":true, "items":items
            })))
            .expect(1)
            .mount(&server)
            .await;
        for (reference, sha) in [("dev", SHA), ("HEAD", "f".repeat(SHA.len()).as_str())] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/repos/a/b/commits/{reference}")))
                .respond_with(ResponseTemplate::new(200).set_body_string(sha))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "full_name":"a/b", "default_branch":"main"
            })))
            .expect(u64::from(!filtered))
            .mount(&server)
            .await;
        let mut row = json!({"owner":"a", "repo":"b", "ref":"dev", "keywords":["needle"],
                             "extensions":["rs"], "testCode":"exclude"});
        if filtered {
            row["include"] = json!(["src/*.rs"]);
        }
        let out = run_code(&server, row).await.expect("empty partial index");
        let data = &out.data;
        assert_eq!(out.status, Some("empty"), "{data}");
        assert_eq!(data["coverage"]["state"], "partial", "{data}");
        assert_eq!(data["isPartial"], true, "{data}");
        assert_leads_valid(data);
        let tree = &related_call(data, "ghStructure", |_| true)["input"]["queries"][0];
        assert_eq!(tree["ref"], SHA, "{data}");
        if filtered {
            assert_eq!(tree["include"], json!(["src/*.rs"]), "{data}");
        } else {
            let globs = tree["include"].as_array().expect("extensions");
            let files = crate::include_globs::IncludeGlobs::new(
                globs.iter().map(|glob| glob.as_str().expect("glob")),
            )
            .expect("valid extension globs");
            for path in ["a.rs", "src/lib.rs", "tests/name.RS", "src/name.rS"] {
                assert!(files.matches(path, false), "{data}");
            }
            assert!(!files.matches("a.js", false), "{data}");
        }
        assert_eq!(tree["testCode"], "exclude", "{data}");
        let reason = data["coverage"]["reason"]
            .as_str()
            .expect("scope limitation");
        assert!(reason.contains("unproven"), "{data}");
        if filtered {
            assert!(!reason.contains("returned no file"), "{data}");
        }
        let requests = server.received_requests().await.expect("recorded");
        assert!(requests.iter().all(
            |req| !req.url.path().contains("/trees/") && !req.url.path().contains("/contents/")
        ));
    }
}

#[tokio::test]
async fn path_regex_refills_locally_and_follows_the_walk() {
    let server = MockServer::builder().start().await;
    index(&server, &["src/k.rs", "src/deep/k.rs", "src/deep/k2.rs"]).await;
    let pattern = "^deep/k.*[.]rs$";
    let out = run_code(
        &server,
        json!({"owner":"a", "matchString":["k"], "matchIn":["path"], "path":"src",
               "pathRegex":pattern, "limit":1}),
    )
    .await
    .expect("filtered page");
    assert_eq!(listed(&out), ["src/deep/k.rs"], "{}", out.data);
    assert!(
        out.data["warnings"]
            .to_string()
            .contains("pathRegex left out 1 file")
    );
    let next = serde_json::to_value(next_page(&out)).expect("continued search");
    assert_eq!(next["pathRegex"], pattern);
    let last = run_code(&server, next).await.expect("next page");
    assert_eq!(listed(&last), ["src/deep/k2.rs"]);
    assert!(searched(&server).await.iter().all(|q| !q.contains("deep")));
}
