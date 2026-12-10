//! Comparisons past GitHub's file cap: tree-derived paths, include scopes and path-history leads.

use super::{BASE_SHA, HEAD_SHA, mount_capped_compare};
use crate::support::{self};
use octocode_test_support::json_fixture;
use serde_json::json;
use support::{Workspace, call, row_data, row_status};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A path scope past GitHub's 300-file compare list is not "unchanged": the
/// row warns and leads to the path's commits up to the pinned head.
#[tokio::test]
async fn capped_compare_with_a_path_leads_to_the_path_history() {
    let server = MockServer::builder().start().await;
    mount_capped_compare(&server).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let out = call(
        &runtime,
        "ghGetHistoryItem",
        json_fixture(
            r#"{
                "operation": "compare",
                "owner": "a",
                "repo": "b",
                "baseRef": "v1",
                "headRef": "v2",
                "include": ["lib/late.rs"]
            }"#,
        ),
    )
    .await
    .expect("compare");
    let data = row_data(&out).clone();
    assert_eq!(data["files"], json!([]), "{data}");
    let lead = support::checks::related_call(&data, "ghSearchHistory", |input| {
        input["queries"][0]["operation"] == "commit"
    });
    assert_eq!(lead["tool"], "ghSearchHistory", "{data}");
    // The listing's first page, and beside it the list's size read.
    for (size_read, sent) in [(false, 1..=1), (true, 0..=1)] {
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/commits"))
            .and(query_param("path", "lib/late.rs"))
            .and(query_param("sha", HEAD_SHA))
            .and(support::list_size_read(size_read))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(sent)
            .mount(&server)
            .await;
    }
    let scoped = call(&runtime, "ghSearchHistory", lead["input"].clone())
        .await
        .expect("scoped history");
    assert_eq!(
        row_status(&scoped),
        "empty",
        "{}",
        scoped.structured_content
    );
    assert!(
        data["warnings"].to_string().contains("lib/late.rs"),
        "{data}"
    );
    // A file read pages the range's commits apart (none shown; `aheadBy`
    // counts them once, no empty page block repeats it), scoped by the same
    // `include`: the page lists the commits that change the path, each by
    // its headline (the first commit alone changes it here).
    assert!(data.get("commits").is_none(), "{data}");
    assert_eq!(data["aheadBy"], 150, "{data}");
    assert!(
        data.pointer("/sectionPagination/commits").is_none(),
        "{data}"
    );
    let page = data["next"]["commits"]["input"].clone();
    let touching = format!("{:040x}", 1000);
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            r"^/api/v3/repos/a/b/commits/[0-9a-f]{40}$",
        ))
        .respond_with(move |request: &wiremock::Request| {
            let sha = request.url.path().rsplit('/').next().unwrap_or_default();
            let changed = if sha == touching { "lib/late.rs" } else { "src/f000.rs" };
            ResponseTemplate::new(200).set_body_json(json!({"sha": sha,
                "files": [{"filename": changed, "status": "modified", "additions": 1, "deletions": 1}]}))
        })
        .mount(&server)
        .await;
    let listed = call(&runtime, "ghGetHistoryItem", page)
        .await
        .expect("commit page");
    assert_eq!(
        row_data(&listed)["commits"].as_array().map(Vec::len),
        Some(1),
        "{}",
        listed.structured_content
    );
    let commit = &row_data(&listed)["commits"][0];
    assert_eq!(
        octocode_test_support::commit_field(commit, "messageHeadline"),
        "c0",
        "{commit}"
    );
    assert!(commit.get("message").is_none(), "{commit}");
    runtime.close().await;
}

/// Past GitHub's 300-file compare list the two commits' trees name every
/// other changed path (react v18.2.0...v19.0.0: 300 of thousands): the
/// file list is complete, those rows carry no line counts, and no cap
/// marker or commit-walk lead remains.
#[tokio::test]
async fn capped_compare_reaches_every_changed_path_through_the_trees() {
    let server = MockServer::builder().start().await;
    mount_capped_compare(&server).await;
    let entry =
        |path: &str, sha: &str| json!({"path":path,"type":"blob","mode":"100644","sha":sha});
    let listed = |sha: &str| {
        (0..300)
            .map(|n| entry(&format!("src/f{n:03}.rs"), sha))
            .collect::<Vec<_>>()
    };
    let mut base = listed(&"4".repeat(40));
    base.push(entry("lib/old.rs", &"5".repeat(40)));
    base.push(entry("lib/same.rs", &"6".repeat(40)));
    let mut head = listed(&"3".repeat(40));
    head.push(entry("lib/new.rs", &"7".repeat(40)));
    head.push(entry("lib/same.rs", &"6".repeat(40)));
    for (sha, tree) in [(BASE_SHA, base), (HEAD_SHA, head)] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/git/trees/{sha}")))
            .and(query_param("recursive", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"sha":sha,"truncated":false,"tree":tree})),
            )
            .expect(1)
            .mount(&server)
            .await;
    }
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let read = call(
        &runtime,
        "ghGetHistoryItem",
        json_fixture(
            r#"{
                "operation": "compare",
                "owner": "a",
                "repo": "b",
                "baseRef": "v1",
                "headRef": "v2",
                "sections": ["files"],
                "include": ["lib/**"]
            }"#,
        ),
    )
    .await
    .expect("compare past the cap");
    let data = row_data(&read).clone();
    assert_eq!(row_status(&read), "success", "{data}");
    assert_eq!(
        super::file_paths(&data["files"]),
        ["lib/new.rs", "lib/old.rs"]
    );
    assert!(data.get("partialReasons").is_none(), "{data}");
    assert!(data["next"]["listCommits"].is_null(), "{data}");
    assert!(data["warnings"].to_string().contains("trees"), "{data}");
    runtime.close().await;
}

/// `include` scopes a comparison's files like a pull request's; past
/// GitHub's 300-file compare list a scoped path is disclosed as possibly
/// missing, with the path's commit history as the lead.
#[tokio::test]
async fn compare_include_scopes_files_and_capped_scope_leads_to_path_history() {
    let server = MockServer::builder().start().await;
    mount_capped_compare(&server).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let listed = call(
        &runtime,
        "ghGetHistoryItem",
        json_fixture(
            r#"{
                "operation": "compare",
                "owner": "a",
                "repo": "b",
                "baseRef": "v1",
                "headRef": "v2",
                "include": ["src/f001.rs", "src/f2*.rs"]
            }"#,
        ),
    )
    .await
    .expect("compare include");
    let data = row_data(&listed).clone();
    assert_eq!(row_status(&listed), "success", "{data}");
    let files = data["files"].to_string();
    assert!(
        files.contains("f001.rs") && files.contains("f200.rs"),
        "{data}"
    );
    assert!(!files.contains("f002.rs"), "{data}");
    // A provider cap leaves the scoped count partial even when the shown
    // inventory fits on one response page.
    assert!(data.get("changedFileCount").is_none(), "{data}");
    assert!(
        data.pointer("/sectionPagination/files/total").is_none()
            && data["partialReasons"]
                .as_array()
                .is_some_and(|reasons| !reasons.is_empty()),
        "{data}"
    );
    assert_eq!(files.matches(".rs").count(), 101, "{data}");
    let beyond = call(
        &runtime,
        "ghGetHistoryItem",
        json_fixture(
            r#"{
                "operation": "compare",
                "owner": "a",
                "repo": "b",
                "baseRef": "v1",
                "headRef": "v2",
                "include": ["lib/**"]
            }"#,
        ),
    )
    .await
    .expect("compare include beyond cap");
    let data = row_data(&beyond).clone();
    assert!(
        data["warnings"].to_string().contains("300 changed files"),
        "{data}"
    );
    let lead = support::checks::related_call(&data, "ghSearchHistory", |input| {
        input["queries"][0]["operation"] == "commit"
    });
    // The listing's first page, and beside it the list's size read.
    for (size_read, sent) in [(false, 1..=1), (true, 0..=1)] {
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/commits"))
            .and(query_param("path", "lib/"))
            .and(query_param("sha", HEAD_SHA))
            .and(support::list_size_read(size_read))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(sent)
            .mount(&server)
            .await;
    }
    let scoped = call(&runtime, "ghSearchHistory", lead["input"].clone())
        .await
        .expect("scoped history");
    assert_eq!(
        row_status(&scoped),
        "empty",
        "{}",
        scoped.structured_content
    );
    runtime.close().await;
}
