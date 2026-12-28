//! `sections: ["hunks"]`: the changed files with each file's hunk headers,
//! so a reader picks a patch without reading every patch.
use super::*;

const TWO_HUNKS: &str =
    "@@ -10,2 +10,2 @@ fn parse()\n keep\n-old\n+new\n@@ -40,1 +40,2 @@ impl Lexer\n x\n+y";

fn rows(files: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for row in files.as_array().into_iter().flatten() {
        match row {
            Value::String(text) => out.push(text.clone()),
            Value::Object(group) => {
                for (dir, rows) in group {
                    for row in rows.as_array().into_iter().flatten() {
                        out.push(format!("{dir}{}", row.as_str().unwrap_or_default()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[tokio::test]
async fn a_hunks_read_lists_each_files_hunk_headers_and_no_patch_text() {
    let server = MockServer::builder().start().await;
    let mut raw = commit_raw(HEAD, "two files");
    raw["parents"] = json!([{"sha":BASE}]);
    raw["files"] = json!([
        {"filename":"src/lex.rs","status":"modified","additions":2,"deletions":1,"patch":TWO_HUNKS},
        {"filename":"logo.png","status":"added","additions":0,"deletions":0,"sha":"9"}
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
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,"sections":["hunks"]}),
    )
    .await;
    assert_history_page_contract(&out);
    assert_eq!(
        rows(&out["files"]),
        vec![
            "M +2 -1 src/lex.rs\n@@ -10,2 +10,2 @@ fn parse()\n@@ -40,1 +40,2 @@ impl Lexer"
                .to_owned(),
            "A +0 -0 !binary logo.png".to_owned(),
        ],
        "{out}"
    );
    assert!(!out.to_string().contains("+new"), "no patch text: {out}");
}

#[tokio::test]
async fn a_pull_request_hunks_read_takes_its_headers_from_the_file_list() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({"number":1,"title":"t","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD},"base":{"sha":BASE},"changed_files":1}),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls/1/files",
        200,
        json!([{"filename":"src/lex.rs","status":"modified","additions":2,"deletions":1,
            "patch":TWO_HUNKS,"sha":"9"}]),
    )
    .await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
            "sections":["hunks"]}),
    )
    .await;
    assert_history_page_contract(&out);
    let pr = &out["pullRequests"][0];
    assert_eq!(
        rows(&pr["files"]),
        vec!["M +2 -1 src/lex.rs\n@@ -10,2 +10,2 @@ fn parse()\n@@ -40,1 +40,2 @@ impl Lexer"],
        "{out}"
    );
    assert_eq!(pr["changedFileCount"], 1, "{out}");
}

#[tokio::test]
async fn renamed_hunk_rows_keep_both_paths_through_the_output_contract() {
    let server = MockServer::builder().start().await;
    let mut raw = commit_raw(HEAD, "two renames");
    raw["parents"] = json!([{"sha":BASE}]);
    let renamed = |name: &str, old: &str| {
        json!({"filename":name,"previous_filename":old,"status":"renamed",
            "additions":2,"deletions":1,"patch":TWO_HUNKS})
    };
    raw["files"] = json!([
        renamed("long-directory/a <- b", "c"),
        renamed("long-directory/a", "b <- c"),
        renamed("first\n@@ fake", "third"),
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
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,"sections":["hunks"]}),
    )
    .await;
    assert_history_page_contract(&out);
    let group = &out["files"][0]["long-directory/"];
    assert_eq!(group[0]["path"], "a <- b");
    assert_eq!(group[0]["previousPath"], "c");
    assert_eq!(group[1]["path"], "a");
    assert_eq!(group[1]["previousPath"], "b <- c");
    assert_eq!(out["files"][1]["path"], "first\n@@ fake");
    for row in [&group[0], &group[1], &out["files"][1]] {
        assert_eq!(row["change"], "R +2 -1");
        assert_eq!(
            row["hunks"],
            json!([
                "@@ -10,2 +10,2 @@ fn parse()",
                "@@ -40,1 +40,2 @@ impl Lexer"
            ])
        );
        assert!(row.get("patch").is_none());
    }
}
