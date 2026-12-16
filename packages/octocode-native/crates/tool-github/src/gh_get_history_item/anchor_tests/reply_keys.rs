//! What a history item states beside its evidence, each only where no other
//! value gives it: a changed file's status and counts as the one `change`
//! spelling its inventory row uses, `bot` only where the author's name does
//! not say it, an inline comment's span as `line` (first) and `endLine`
//! (last), `state` only where `mergedAt` does not say it, a comment count
//! only where the rows do not list every one, and a commit's author as the
//! login every other row states.
use super::*;
use octocode_test_support::json_fixture;

/// A commit of one changed file `src/a.rs` at [`HEAD`].
async fn mount_commit(server: &MockServer) {
    let mut raw = commit_raw(HEAD, "Fix parser");
    raw["parents"] = json!([{"sha":BASE}]);
    raw["stats"] = json_fixture(r#"{"additions": 1, "deletions": 1}"#);
    raw["files"] = json!([changed_file("src/a.rs")]);
    raw["commit"]["committer"] = json!({"name":"Ada","email":"a@x","date":"2024-01-01T00:00:00Z"});
    mount_json(
        server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
}

/// A patch row states its file's status letter and counts as one `change`
/// value, spelled as the inventory row of the same file spells them.
#[tokio::test]
async fn a_patch_row_states_its_change_as_the_inventory_spells_it() {
    let server = MockServer::builder().start().await;
    mount_commit(&server).await;
    let row = json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD});
    let mut listed = row.clone();
    listed["sections"] = json!(["files"]);
    let inventory = read(&server, listed).await;
    let line = inventory["files"][0].as_str().expect("an inventory row");
    let change = line
        .strip_suffix(" src/a.rs")
        .expect("the row names its path");
    let mut patched = row;
    patched["sections"] = json!(["patches"]);
    let out = read(&server, patched).await;
    let file = &out["files"][0];
    assert_eq!(file["path"], "src/a.rs", "{out}");
    assert_eq!(file["change"], change, "{out}");
    for gone in ["status", "additions", "deletions"] {
        assert!(file.get(gone).is_none(), "{gone}: {out}");
    }
    assert!(file["patch"].is_string(), "{out}");
}

/// A commit states its author by the login every other row names, then the
/// git name and email the login does not say, with `authoredAt` beside it:
/// the one read of a commit loses no part of who wrote it.
#[tokio::test]
async fn a_commit_states_its_author_as_a_login_with_its_git_identity_and_when() {
    let server = MockServer::builder().start().await;
    mount_commit(&server).await;
    let out = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD}),
    )
    .await;
    assert_eq!(out["author"], "ada (Ada <a@x>)", "{out}");
    assert_eq!(out["authoredAt"], "2024-01-01T00:00:00Z", "{out}");
    assert_history_page_contract(&out);
}

async fn mount_pr(server: &MockServer, merged: bool) {
    let mut pr = json!({"number":1,"title":"Fix","state":"open","user":{"login":"ada"},
        "head":{"sha":HEAD,"ref":"fix"},"base":{"sha":BASE,"ref":"main"},
        "changed_files":0,"comments":2,"review_comments":2,
        "additions":1,"deletions":1,"created_at":"2024-01-01T00:00:00Z"});
    if merged {
        pr["state"] = json!("closed");
        pr["merged"] = json!(true);
        pr["merged_at"] = json!("2024-02-01T00:00:00Z");
        pr["merge_commit_sha"] = json!(MERGE_BASE);
    }
    mount_json(server, "/api/v3/repos/o/r/pulls/1", 200, pr).await;
    let comment = |id: u64, login: &str, kind: &str| {
        json!({"id":id,"user":{"login":login,"type":kind},"body":format!("from {login}"),
            "created_at":"2024-01-01T00:00:00Z"})
    };
    mount_json(
        server,
        "/api/v3/repos/o/r/issues/1/comments",
        200,
        json!([
            comment(1, "dependabot[bot]", "Bot"),
            comment(2, "ci-runner", "Bot")
        ]),
    )
    .await;
    let mut spanned = comment(3, "amy", "User");
    spanned["path"] = json!("src/a.rs");
    spanned["start_line"] = json!(3);
    spanned["line"] = json!(5);
    spanned["side"] = json!("RIGHT");
    spanned["commit_id"] = json!(HEAD);
    let mut one = comment(4, "rev", "User");
    one["path"] = json!("src/a.rs");
    one["line"] = json!(9);
    one["side"] = json!("RIGHT");
    one["commit_id"] = json!(HEAD);
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1/comments",
        200,
        json!([spanned, one]),
    )
    .await;
}

/// `bot` marks only an author whose name does not end in `[bot]`; an inline
/// comment's span is `line` (its first line) and `endLine` (its last, when
/// it spans several); a section listing every comment states no count of
/// them.
#[tokio::test]
async fn discussion_rows_state_bot_spans_and_counts_once() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, false).await;
    let out = read(
        &server,
        json_fixture(
            r#"{"operation":"pullRequest","owner":"o","repo":"r","number":1,
                "sections":["comments","reviewComments"]}"#,
        ),
    )
    .await;
    let pr = &out["pullRequests"][0];
    let comments = pr["comments"].as_array().expect("comments");
    for comment in comments {
        let named = comment["author"]
            .as_str()
            .is_some_and(|author| author.ends_with("[bot]"));
        assert_eq!(
            comment.get("bot").is_some(),
            !named && comment["author"] == "ci-runner",
            "{comment}"
        );
    }
    let inline = pr["reviewComments"].as_array().expect("review comments");
    assert_eq!(inline.len(), 2, "{out}");
    for comment in inline {
        assert!(comment.get("startLine").is_none(), "{comment}");
    }
    assert_eq!(
        (&inline[0]["line"], &inline[0]["endLine"]),
        (&json!(3), &json!(5)),
        "{out}"
    );
    assert_eq!(inline[1]["line"], 9, "{out}");
    assert!(inline[1].get("endLine").is_none(), "{out}");
    // Every comment of each section is listed: the rows count them.
    assert!(pr.get("commentsCount").is_none(), "{out}");
    assert!(pr.get("reviewCommentsCount").is_none(), "{out}");
    assert_history_page_contract(&out);
}

/// A summary lists no comment: its counts are the only statement of them,
/// and stay. A merged pull request's `mergedAt` says it merged: no `state`
/// restates it.
#[tokio::test]
async fn a_merged_summary_states_merged_at_and_its_counts() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, true).await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,"sections":["stats"]}),
    )
    .await;
    let pr = &out["pullRequests"][0];
    assert_eq!(pr["mergedAt"], "2024-02-01T00:00:00Z", "{out}");
    assert!(pr.get("state").is_none(), "{out}");
    assert_eq!(pr["commentsCount"], 2, "{out}");
    assert_eq!(pr["reviewCommentsCount"], 2, "{out}");
}

/// A file GitHub sent no patch for says why (`patchUnavailable`) and the
/// row states the gap as a declared reason (`partialReasons`): no file row
/// and no history row is marked partial without one.
#[tokio::test]
async fn a_patchless_file_is_a_declared_partial_reason_of_its_row() {
    let server = MockServer::builder().start().await;
    let mut raw = commit_raw(HEAD, "Add assets");
    raw["parents"] = json!([{"sha":BASE}]);
    raw["files"] = json!([
        {"filename": "data/big.json", "status": "modified", "additions": 4000,
            "deletions": 10, "sha": "4444444444444444444444444444444444444444"},
        changed_file("src/a.rs")
    ]);
    mount_json(
        &server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
    let out = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,"sections":["patches"]}),
    )
    .await;
    let files = out["files"].as_array().expect("files");
    let patchless = files
        .iter()
        .find(|file| file["path"] == "data/big.json")
        .unwrap_or_else(|| panic!("the patchless file: {out}"));
    assert!(patchless["patchUnavailable"].is_string(), "{out}");
    for file in files {
        assert!(file.get("isPartial").is_none(), "{out}");
    }
    let reasons = out["partialReasons"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(reasons.contains(&json!("patchUnavailable")), "{out}");
    if out.get("isPartial").is_some() {
        assert!(!reasons.is_empty(), "{out}");
    }
}
