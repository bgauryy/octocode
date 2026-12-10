//! Repeats inside one running runtime: a repeated search spends one search, and
//! a branch resolves once per call, with no session memo.

use crate::support::{Workspace, call, row_data, row_status};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_test_support::json_fixture;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

/// An identical repository or history search repeated in one session spends
/// one search and answers the same evidence: GitHub search has no validator,
/// so inside the window its answer stands, and the repeats wait for nothing.
#[tokio::test]
async fn repeated_repository_and_history_searches_spend_one_search() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "full_name": "a/ripgrep",
                        "name": "ripgrep",
                        "html_url": "https://github.com/a/ripgrep",
                        "default_branch": "main",
                        "created_at": null,
                        "updated_at": null,
                        "pushed_at": null,
                        "language": "Rust",
                        "homepage": null,
                        "license": null
                    }
                ]
            }"#,
        )))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/issues"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 1,
                "incomplete_results": false,
                "items": [
                    {
                        "number": 700,
                        "title": "Merged change",
                        "state": "closed",
                        "user": {"login": "alice"},
                        "labels": [],
                        "pull_request": {"merged_at": "2026-01-01T00:00:00Z"}
                    }
                ]
            }"#,
        )))
        .expect(1)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let repo = json_fixture(r#"{"operation": "search", "keywords": ["ripgrep"]}"#);
    let history = json_fixture(
        r#"{
            "operation": "pullRequest",
            "owner": "a",
            "repo": "b",
            "filters": {"isMerged": true}
        }"#,
    );
    let mut first = Vec::new();
    for (tool, query) in [("ghSearchRepo", &repo), ("ghSearchHistory", &history)] {
        let outcome = call(&runtime, tool, query.clone()).await.unwrap();
        assert_eq!(
            row_status(&outcome),
            "success",
            "{}",
            outcome.structured_content
        );
        first.push(row_data(&outcome).clone());
    }
    let started = std::time::Instant::now();
    for _ in 0..3 {
        for (index, (tool, query)) in [("ghSearchRepo", &repo), ("ghSearchHistory", &history)]
            .into_iter()
            .enumerate()
        {
            let outcome = call(&runtime, tool, query.clone()).await.unwrap();
            let mut data = row_data(&outcome).clone();
            assert!(data["observedAt"].is_string(), "{tool}: {data}");
            data.as_object_mut().unwrap().remove("observedAt");
            assert_eq!(&data, &first[index], "{tool} repeat");
        }
    }
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(1),
        "six repeats took {elapsed:?}"
    );
    server.verify().await;
    runtime.close().await;
}

/// A branch resolves once per call: a file read and a later commit read of
/// several file batches on the same branch each resolve it afresh (no
/// session memo), and every batch of the commit read reads the one SHA its
/// call pinned.
#[tokio::test]
async fn each_call_resolves_its_branch_once_and_batches_read_the_pinned_sha() {
    const SHA: &str = "2222222222222222222222222222222222222222";
    let server = MockServer::builder().start().await;
    let base_url = server.uri();
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("^/api/v3/repos/a/b/commits/"))
        .respond_with(move |request: &Request| {
            if request
                .headers
                .get("accept")
                .is_some_and(|accept| accept == "application/vnd.github.sha")
            {
                return ResponseTemplate::new(200).set_body_string(SHA);
            }
            let first = request.url.query_pairs().all(|(key, value)| key != "page" || value == "1");
            let file = |name: String| {
                json!({"filename":name,"status":"modified","additions":1,"deletions":1,
                    "patch":"@@ -1 +1 @@\n-old\n+new"})
            };
            let files: Vec<_> = if first {
                (0..100).map(|i| file(format!("f-{i:03}.rs"))).collect()
            } else {
                vec![file("last.rs".to_owned())]
            };
            let mut response = ResponseTemplate::new(200).set_body_json(json!({
                "sha": SHA, "files": files,
                "commit": {"message": "change",
                    "author": {"name":"Ada","email":"a@x","date":"2024-01-01T00:00:00Z"}}
            }));
            if first {
                response = response.insert_header(
                    "Link",
                    format!("<{base_url}/api/v3/repos/a/b/commits/{SHA}?page=2&per_page=100>; rel=\"next\""),
                );
            }
            response
        })
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "source.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/source.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file", "encoding":"base64", "content":STANDARD.encode("source body\n")
        })))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let file = json_fixture(
        r#"{
            "owner": "a",
            "repo": "b",
            "path": "source.rs",
            "ref": "main"
        }"#,
    );
    let outcome = call(&runtime, "ghGetFileContent", file).await.unwrap();
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    let commit = json_fixture(
        r#"{
            "operation": "commit",
            "owner": "a",
            "repo": "b",
            "ref": "main",
            "sections": ["files"],
            "include": ["last.rs"]
        }"#,
    );
    let outcome = call(&runtime, "ghGetHistoryItem", commit).await.unwrap();
    assert_eq!(
        row_status(&outcome),
        "success",
        "{}",
        outcome.structured_content
    );
    assert_eq!(row_data(&outcome)["commitSha"], SHA);
    let requests = server.received_requests().await.unwrap();
    let resolutions = requests
        .iter()
        .filter(|request| request.url.path() == "/api/v3/repos/a/b/commits/main")
        .count();
    assert_eq!(resolutions, 2, "one branch resolution per call");
    let batches = requests
        .iter()
        .filter(|request| request.url.path().contains("/commits/"))
        .filter(|request| request.url.path() != "/api/v3/repos/a/b/commits/main")
        .collect::<Vec<_>>();
    assert!(batches.len() > 1, "a multi-batch read");
    assert!(
        batches
            .iter()
            .all(|request| request.url.path().ends_with(SHA)),
        "the commit batches read the pinned SHA"
    );
    runtime.close().await;
}

/// A GraphQL search index of creation seconds: each aliased `search` counts
/// the repositories created at or before its query's `created:<=` bound.
struct CreatedCounts(Vec<i64>);

impl wiremock::Respond for CreatedCounts {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: serde_json::Value = serde_json::from_slice(&request.body).expect("GraphQL body");
        let mut data = serde_json::Map::new();
        for (name, term) in body["variables"].as_object().into_iter().flatten() {
            let to = term
                .as_str()
                .and_then(|term| term.split("created:<=").nth(1))
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
                .map(|(secs, _)| secs)
                .expect("a created bound");
            let count = self.0.iter().filter(|at| **at <= to).count();
            data.insert(
                format!("p{}", &name[1..]),
                json!({"repositoryCount": count}),
            );
        }
        ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
    }
}

/// A search past GitHub's 1,000-result window states its `next.split`, cut
/// by counts GitHub's GraphQL search gives. Repeated in one session inside
/// the search window, the call sends nothing at all: the counts are search
/// answers too, kept and reused with the page, and the parts they cut are
/// the same.
#[tokio::test]
async fn a_repeated_capped_search_and_its_split_counts_send_nothing() {
    const MATCHED: usize = 2_500;
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": MATCHED,
            "incomplete_results": false,
            "items": [{
                "full_name": "a/router", "name": "router",
                "html_url": "https://github.com/a/router", "default_branch": "main",
                "created_at": null, "updated_at": null, "pushed_at": null,
                "language": "JavaScript", "homepage": null, "license": null
            }]
        })))
        .mount(&server)
        .await;
    // Spread over the last ten years, up to a day before now.
    let now = octocode_runtime_base::civil_date::unix_secs();
    let created = (0..MATCHED)
        .map(|n| now - 86_400 - i64::try_from(n).expect("count") * 126_000)
        .collect::<Vec<_>>();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(CreatedCounts(created))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let query = json_fixture(r#"{"operation": "search", "keywords": ["router"], "limit": 1}"#);
    let sent = |requests: &[Request]| {
        requests
            .iter()
            .map(|request| format!("{} {}", request.method, request.url.path()))
            .collect::<Vec<_>>()
    };
    let first = call(&runtime, "ghSearchRepo", query.clone()).await.unwrap();
    let first_data = row_data(&first).clone();
    assert!(
        first_data["next"]["split"].is_object(),
        "{}",
        first.structured_content
    );
    let after_first = server.received_requests().await.unwrap();
    let first_sent = sent(&after_first);
    assert_eq!(
        first_sent
            .iter()
            .filter(|r| r.ends_with("/search/repositories"))
            .count(),
        1,
        "{first_sent:?}"
    );
    assert!(
        first_sent.iter().any(|r| r == "POST /api/graphql"),
        "the split counts: {first_sent:?}"
    );
    for _ in 0..2 {
        let outcome = call(&runtime, "ghSearchRepo", query.clone()).await.unwrap();
        let mut data = row_data(&outcome).clone();
        assert!(data["observedAt"].is_string(), "{data}");
        data.as_object_mut().unwrap().remove("observedAt");
        // The same page and the same parts (`next.split`).
        assert_eq!(data, first_data, "the same page and parts");
    }
    let repeats = sent(&server.received_requests().await.unwrap()[after_first.len()..]);
    assert!(
        repeats.is_empty(),
        "repeats inside the window sent {repeats:?}"
    );
    runtime.close().await;
}

/// A pull-request search ranked by comments states each pull request's
/// whole comment count, read by GraphQL for the page. Repeated in one
/// session inside the search window, the call sends nothing: the counts are
/// part of the page's answer, kept and reused with it.
#[tokio::test]
async fn a_repeated_pull_request_search_and_its_comment_counts_send_nothing() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/issues"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 1,
            "incomplete_results": false,
            "items": [{
                "number": 700,
                "node_id": "PR_700",
                "title": "Talked-over change",
                "state": "closed",
                "comments": 3,
                "user": {"login": "alice"},
                "labels": [],
                "pull_request": {"merged_at": "2026-01-01T00:00:00Z"}
            }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"nodes": [{"id": "PR_700", "totalCommentsCount": 9}]}
        })))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let query = json_fixture(
        r#"{"operation": "pullRequest", "owner": "a", "repo": "b", "sort": {"by": "commentsCount", "order": "desc"}}"#,
    );
    let first = call(&runtime, "ghSearchHistory", query.clone())
        .await
        .unwrap();
    assert_eq!(
        row_status(&first),
        "success",
        "{}",
        first.structured_content
    );
    let first_data = row_data(&first).clone();
    assert!(
        first_data.to_string().contains('9'),
        "the whole comment count: {first_data}"
    );
    let after_first = server.received_requests().await.unwrap();
    assert!(
        after_first
            .iter()
            .any(|request| request.url.path() == "/api/graphql"),
        "the counts were read by GraphQL"
    );
    for _ in 0..2 {
        let outcome = call(&runtime, "ghSearchHistory", query.clone())
            .await
            .unwrap();
        let mut data = row_data(&outcome).clone();
        assert!(data["observedAt"].is_string(), "{data}");
        data.as_object_mut().unwrap().remove("observedAt");
        assert_eq!(data, first_data, "the same page and counts");
    }
    let repeats = server.received_requests().await.unwrap()[after_first.len()..]
        .iter()
        .map(|request| format!("{} {}", request.method, request.url.path()))
        .collect::<Vec<_>>();
    assert!(
        repeats.is_empty(),
        "repeats inside the window sent {repeats:?}"
    );
    runtime.close().await;
}
