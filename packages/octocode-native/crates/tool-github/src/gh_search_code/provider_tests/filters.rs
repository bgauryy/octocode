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
        assert!(q.contains("-path:test -path:tests"), "{q}");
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

/// An include of `*.<ext>` globs alone is sent as one `extension:` search
/// each, as `extensions` is.
#[tokio::test]
async fn include_extension_globs_search_each_extension() {
    let server = MockServer::builder().start().await;
    for (extension, path_) in [("rs", "src/a.rs"), ("go", "src/b.go")] {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param_contains("q", format!("extension:{extension}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": 1, "incomplete_results": false, "items": [item(path_)]
            })))
            .mount(&server)
            .await;
    }
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "include": ["*.rs", "*.go"]}),
    )
    .await
    .expect("a page");
    assert_eq!(listed(&out), ["src/a.rs", "src/b.go"], "{}", out.data);
    assert_eq!(searched(&server).await.len(), 2);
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
