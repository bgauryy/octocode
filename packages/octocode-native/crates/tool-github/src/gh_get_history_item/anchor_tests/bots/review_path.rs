//! Review scope belongs to the root even when a later reply names another path.
use super::*;

async fn mount_threads(server: &MockServer, entries: Vec<Value>) {
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({"number":1,"title":"Review","state":"open","user":{"login":"ada"},
          "head":{"sha":HEAD},"base":{"sha":BASE},"review_comments":entries.len()}),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/pulls/1/comments"))
        .respond_with(paged_like_github(server.uri(), entries, Value::Array))
        .mount(server)
        .await;
}

fn scoped() -> Value {
    json!({"owner":"o","repo":"r","operation":"pullRequest","number":1,"reviewPath":"src/a.rs"})
}

#[tokio::test]
async fn review_path_preserves_the_whole_answered_thread_across_batches_and_cursors() {
    let server = MockServer::builder().start().await;
    let batch = octocode_github::MAX_PER_PAGE as u64;
    let mut entries = vec![inline(1, "ci[bot]", "Bot")];
    for id in 2..=batch {
        let mut other = inline(id, "bob", "User");
        other["path"] = json!("src/A.rs");
        entries.push(other);
    }
    let mut response = reply(batch + 1, "amy", "User", 1);
    response["path"] = json!("src/renamed.rs");
    entries.extend([
        response,
        reply(batch + 2, "ci[bot]", "Bot", 1),
        reply(batch + 3, "amy", "User", 2),
        inline(batch + 4, "ci[bot]", "Bot"),
        inline(batch + 5, "bob", "User"),
    ]);
    mount_threads(&server, entries).await;
    let mut row = scoped();
    row["bots"] = json!(false);
    row["matchString"] = json!(["amy"]);
    row["pageSize"] = json!(1);
    let expected = [1, batch + 1, batch + 2].map(|id| id.to_string());
    let mut walked = Vec::new();
    for _ in 0..=expected.len() {
        let out = read(&server, row.clone()).await;
        assert!(out.get("isPartial").is_none(), "{out}");
        walked.extend(ids(&out["pullRequests"][0], "reviewComments"));
        let Some(next) = out.pointer("/pullRequests/0/next/nextPage/input") else {
            break;
        };
        let saved =
            octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next.clone())
                .expect("valid page");
        row = saved["queries"][0].clone();
        assert_eq!(row["reviewPath"], "src/a.rs");
        assert_eq!(row["headSha"], HEAD);
        assert_eq!(row["bots"], false);
    }
    assert_eq!(walked, expected);
    let all = read(&server, scoped()).await;
    assert_eq!(
        ids(&all["pullRequests"][0], "reviewComments"),
        [1, batch + 1, batch + 2, batch + 4, batch + 5].map(|id| id.to_string())
    );
}

#[tokio::test]
async fn review_path_orphan_is_unresolved_even_if_reply_has_a_path() {
    let server = MockServer::builder().start().await;
    mount_threads(&server, vec![reply(2, "amy", "User", 1)]).await;
    let out = read(&server, scoped()).await;
    assert_eq!(out["isPartial"], true, "{out}");
    assert_ne!(out["status"], "empty");
    assert!(out["warnings"].to_string().contains("reviewPath"));
    assert_eq!(out["pullRequests"][0]["reviewComments"], json!([]));
}

#[tokio::test]
async fn review_path_only_follows_inline_branches_of_mixed_walks() {
    let server = MockServer::builder().start().await;
    mount_pr(&server).await;
    for endpoint in ["pulls", "issues"] {
        mount_json(
            &server,
            &format!("/api/v3/repos/o/r/{endpoint}/1/comments"),
            200,
            json!([inline(1, "ada", "User"), inline(2, "amy", "User")]),
        )
        .await;
    }
    let mut row = scoped();
    row["sections"] = json!(["comments", "reviewComments"]);
    row["pageSize"] = json!(1);
    let out = read(&server, row).await;
    let next = out
        .pointer("/pullRequests/0/next/nextPage/input")
        .expect("two axes");
    let saved = octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next.clone())
        .expect("valid mixed page");
    let rows = saved["queries"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(
            row.get("reviewPath").is_some(),
            row["sections"][0] == "reviewComments"
        );
    }
}

#[tokio::test]
async fn announced_comments_without_a_next_link_are_not_complete() {
    let server = MockServer::builder().start().await;
    mount_pr(&server).await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/issues/1/comments",
        200,
        json!([comment(1, "amy", "User")]),
    )
    .await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
        "sections":["comments"]}),
    )
    .await;
    assert_eq!(out["isPartial"], true, "{out}");
    assert!(
        out["partialReasons"]
            .to_string()
            .contains("providerIncompleteResults")
    );
    assert_eq!(
        out["pullRequests"][0]["sectionPagination"]["comments"]["countScope"],
        "partial"
    );
    assert_eq!(ids(&out["pullRequests"][0], "comments"), ["1"]);
    assert!(out["pullRequests"][0].get("next").is_none());
}

#[test]
fn review_path_does_not_replace_file_filters() {
    use super::super::super::Section;
    let mut row = scoped();
    row["include"] = json!(["src/*"]);
    let combined = HistoryItemRequest::from_row(&row).unwrap().sections();
    assert!(combined.has(Section::Files) && combined.has(Section::ReviewComments));
    row["matchString"] = json!(["lane"]);
    let matched = HistoryItemRequest::from_row(&row).unwrap().sections();
    assert!(matched.has(Section::Patches) && matched.has(Section::ReviewComments));
    let files = super::super::super::Sections::of([Section::Patches]);
    files.set_on(&mut row);
    assert!(row.get("reviewPath").is_none());
    assert!(row.get("include").is_some());
}

#[tokio::test]
async fn a_real_review_path_miss_is_complete() {
    let server = MockServer::builder().start().await;
    mount_threads(&server, vec![inline(1, "ada", "User")]).await;
    let mut row = scoped();
    row["reviewPath"] = json!("src/A.rs");
    let out = read(&server, row).await;
    assert_eq!(out["pullRequests"][0]["reviewComments"], json!([]));
    assert!(out.get("isPartial").is_none());
}
