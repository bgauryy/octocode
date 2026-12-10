//! matchString over pull request patches: matching hunks, patchless files, every file page and zero hits.

use super::{
    SHA, mount_file_batches, mount_pr, numbered, pr, raw_patch, rest_file, run, run_status,
};
use crate::support::{self};
use octocode_test_support::json_fixture;
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn match_string_returns_matching_hunks_and_offers_the_whole_patch() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 2).await;
    let body = (1..=200)
        .map(|n| format!(" line {n}\n"))
        .collect::<String>();
    let big = format!("@@ -1,401 +1,401 @@\n{body}-old esbuild\n+new esbuild\n{body}");
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/big.rs", Some(&big), 1, 1),
            rest_file("src/other.rs", Some("@@ -1 +1 @@\n-a\n+b"), 1, 1),
        ]],
        Duration::ZERO,
    )
    .await;
    let data = run(
        &server,
        json_fixture(r#"{"sections": ["patches"], "matchString": ["esbuild"]}"#),
    )
    .await;
    let files = &data["pullRequests"][0]["files"];
    assert_eq!(files.as_array().map(Vec::len), Some(1), "{data}");
    let patch = files[0]["patch"].as_str().expect("patch");
    assert_eq!(
        patch,
        "@@ -1,401 +1,401 @@\n201\t-old esbuild\n201\t+new esbuild\n"
    );
    assert_eq!(files[0]["fullPatchChars"], big.chars().count());
    assert_eq!(data["pullRequests"][0]["headCommitSha"], SHA);
    // Without a patch row the read carries the same slim identity header.
    let (status, none) = run_status(
        &server,
        json_fixture(r#"{"sections": ["patches"], "matchString": ["absent-term"]}"#),
    )
    .await;
    let none_row = &none["pullRequests"][0];
    assert_eq!(none_row["headCommitSha"], SHA, "{none}");
    // Merged, as its `mergedAt` says (no `state` restates it).
    assert!(
        none_row["state"] == "merged"
            || (none_row.get("mergedAt").is_some() && none_row.get("state").is_none()),
        "{none}"
    );
    assert!(none_row.get("title").is_none(), "{none}");
    assert!(none_row.get("bodyPreview").is_none(), "{none}");
    // A matchString that hits no patch line is an empty read, not a summary
    // that looks like an ignored filter; its lead runs the fix: the same
    // read without the literal. With no file scope to drop, no inventory
    // read repeats it less its patches.
    assert_eq!(status, "empty", "{none}");
    assert!(none["hints"].is_null(), "{none}");
    let unfiltered = &crate::support::checks::related_call(&none, "ghGetHistoryItem", |input| {
        input["queries"][0].get("matchString").is_none()
    })["input"]["queries"][0];
    assert!(unfiltered.get("matchString").is_none(), "{none}");
    assert_eq!(
        unfiltered["sections"],
        json_fixture(r#"["patches"]"#),
        "{none}"
    );
    assert!(unfiltered.get("minify").is_none(), "{none}");
    assert!(
        support::checks::find_related_call(&none, "ghGetHistoryItem", |input| input["queries"][0]
            ["sections"]
            == json_fixture(r#"["files"]"#))
        .is_none(),
        "{none}"
    );
    support::checks::assert_leads_valid(&none);
    let only_hits = run(
        &server,
        json_fixture(
            r#"{
                "sections": ["patches"],
                "matchString": ["esbuild"],
                "contextLines": {"before": 0, "after": 0}
            }"#,
        ),
    )
    .await;
    assert_eq!(
        only_hits["pullRequests"][0]["files"][0]["patch"],
        "@@ -1,401 +1,401 @@\n201\t-old esbuild\n201\t+new esbuild\n"
    );
    // A complete narrowed read is what was asked and carries no lead: the
    // whole patch is the same read without the literal (documented), scoped
    // to the file.
    assert!(only_hits.get("related").is_none(), "{only_hits}");
    let whole = json_fixture(r#"{"sections": ["patches"], "include": ["src/big.rs"]}"#);
    // The documented whole-patch read keeps every original patch line.
    let full = run(&server, whole).await;
    let whole = full["pullRequests"][0]["files"][0]["patch"]
        .as_str()
        .unwrap_or("");
    assert_eq!(raw_patch(whole), big, "{full}");
    assert!(whole.contains("\n201\t+new esbuild\n"), "{full}");
}

/// `matchString` searches patches, so a pull-request read with a
/// literal and no content selection searches every patch (within
/// `include`) instead of silently returning only the summary.
#[tokio::test]
async fn match_string_without_content_searches_the_filtered_patches() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 3).await;
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/mod/a.ts", Some("@@ -1 +1 @@\n-x\n+import y"), 1, 1),
            rest_file("src/mod/b.ts", Some("@@ -1 +1 @@\n-x\n+z"), 1, 1),
            rest_file("lib/c.ts", Some("@@ -1 +1 @@\n-x\n+import w"), 1, 1),
        ]],
        Duration::ZERO,
    )
    .await;
    let data = run(
        &server,
        json_fixture(
            r#"{
                "matchString": ["import"],
                "contextLines": {"before": 0, "after": 0},
                "include": ["src/mod/**"]
            }"#,
        ),
    )
    .await;
    let files = data["pullRequests"][0]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let paths = files
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(paths, vec!["src/mod/a.ts"], "{data}");
    assert!(
        files[0]["patch"]
            .as_str()
            .unwrap_or("")
            .contains("+import y"),
        "{data}"
    );
}

/// A patch search never implies absence for files GitHub sent without a
/// patch: it lists them, marks the row partial, and offers a source read at
/// the PR head.
#[tokio::test]
async fn match_string_lists_the_patchless_files_it_could_not_search() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 4).await;
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/hit.ts", Some("@@ -1 +1 @@\n-x\n+import y"), 1, 1),
            rest_file("src/module.ts", None, 900, 12),
            rest_file("src/system.ts", None, 0, 0),
            rest_file("assets/logo.png", None, 0, 0),
        ]],
        Duration::ZERO,
    )
    .await;
    let data = run(
        &server,
        json_fixture(r#"{"sections": ["patches"], "matchString": ["import"]}"#),
    )
    .await;
    // A partial page states it once: partialReasons or a floor countScope, no isPartial.
    assert!(data.get("isPartial").is_none(), "{data}");
    assert!(
        !data["partialReasons"].is_null()
            || data["pagination"]["countScope"]
                .as_str()
                .is_some_and(|scope| scope != "complete"),
        "{data}"
    );
    let reasons = data["partialReasons"].to_string();
    assert!(reasons.contains("patchUnavailable"), "{data}");
    let unsearched = data["pullRequests"][0]["unsearchedFiles"].to_string();
    assert!(unsearched.contains("src/module.ts"), "{data}");
    assert!(unsearched.contains("src/system.ts"), "{data}");
    assert!(
        !unsearched.contains("logo.png"),
        "binary is not text: {data}"
    );
    let read = &data["next"]["searchUnpatchedFile"];
    assert_eq!(read["tool"], "ghGetFileContent", "{data}");
    assert_eq!(read.get("kind"), None);
    assert!(read["input"]["cursor"].is_string());
}

/// A literal search covers every changed file in one call (not 30
/// files a page) and returns hit lines only, so its bytes track the hits.
#[tokio::test]
async fn match_string_covers_every_file_page_in_one_call() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 136).await;
    let hit = |i: usize| {
        rest_file(
            &format!("tests/t{i}.rs"),
            Some(&format!(
                "@@ -1,5 +1,5 @@\n a\n b\n-#![cfg(not(miri))]\n+#![cfg(not(miri))] // {i}\n c\n d\n"
            )),
            1,
            1,
        )
    };
    let mut first = numbered(1, 100);
    for (slot, i) in (0..18).map(|i| (i * 5, i)) {
        first[slot] = hit(i);
    }
    let second = (18..36).map(hit).collect::<Vec<_>>();
    mount_file_batches(&server, vec![first, second], Duration::ZERO).await;
    let data = run(&server, json_fixture(r#"{"matchString": ["miri"]}"#)).await;
    let files = data["pullRequests"][0]["files"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(files.len(), 36, "{data}");
    for file in &files {
        let patch = file["patch"].as_str().unwrap_or("");
        assert!(!patch.contains("\n a\n"), "context leaked: {patch}");
        assert_eq!(file["change"], "M +1 -1", "{file}");
    }
    assert!(
        data["pullRequests"][0]["next"].get("files").is_none(),
        "{data}"
    );
}

/// An `include` scope narrows a body + patch read to the matching files
/// through the full runtime.
#[tokio::test]
async fn include_scopes_a_body_and_patch_read() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 3).await;
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/a.rs", Some("@@ -1 +1 @@\n-a\n+needle"), 1, 1),
            rest_file("docs/b.md", Some("@@ -1 +1 @@\n-a\n+b"), 1, 1),
            rest_file("src/c.rs", Some("@@ -1 +1 @@\n-a\n+c"), 1, 1),
        ]],
        Duration::ZERO,
    )
    .await;
    let flat = run(
        &server,
        json_fixture(r#"{"sections": ["body", "patches"], "include": ["src/**"]}"#),
    )
    .await;
    assert!(flat["pullRequests"][0].get("body").is_some(), "{flat}");
    let paths = flat["pullRequests"][0]["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|f| f["path"].as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    assert_eq!(paths, ["src/a.rs", "src/c.rs"], "{flat}");
}

/// A `matchString` that hits no patch line says so: alone it is an empty
/// row whose lead reads without it (no file scope, so no inventory read);
/// beside a body read that no body line holds either, the body is dropped
/// too and the row is empty, its warnings naming both misses, never a
/// silent summary.
#[tokio::test]
async fn match_string_with_zero_hits_says_so() {
    let server = MockServer::builder().start().await;
    mount_pr(&server, 2).await;
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/a.ts", Some("@@ -1 +1 @@\n-x\n+y"), 1, 1),
            rest_file("src/b.ts", Some("@@ -1 +1 @@\n-x\n+z"), 1, 1),
        ]],
        Duration::ZERO,
    )
    .await;
    let (status, alone) = run_status(
        &server,
        json_fixture(r#"{"matchString": ["absentNeedle"]}"#),
    )
    .await;
    assert_eq!(status, "empty", "{alone}");
    assert!(alone["hints"].is_null(), "{alone}");
    let unfiltered = &crate::support::checks::related_call(&alone, "ghGetHistoryItem", |input| {
        input["queries"][0].get("matchString").is_none()
    })["input"]["queries"][0];
    assert!(unfiltered.get("matchString").is_none(), "{alone}");
    assert_eq!(unfiltered["number"], 9, "{alone}");
    // The literal alone searched every patch; the read without it reads them.
    assert_eq!(
        unfiltered["sections"],
        json_fixture(r#"["patches"]"#),
        "{alone}"
    );
    assert!(
        support::checks::find_related_call(&alone, "ghGetHistoryItem", |input| input["queries"][0]
            ["sections"]
            == json_fixture(r#"["files"]"#))
        .is_none(),
        "{alone}"
    );
    support::checks::assert_leads_valid(&alone);
    let (status, with_body) = run_status(
        &server,
        json_fixture(
            r#"{
                "sections": ["body", "patches"],
                "matchString": ["absentNeedle"]
            }"#,
        ),
    )
    .await;
    assert_eq!(status, "empty", "{with_body}");
    assert!(
        with_body["pullRequests"][0].get("body").is_none(),
        "{with_body}"
    );
    // The warnings state the miss over every listed file and the dropped
    // body; they do not echo the caller's terms, which can be part of a
    // value the read redacted.
    let warnings = with_body["warnings"].to_string();
    assert!(
        warnings.contains("matchString") && warnings.contains("0 of 2"),
        "{with_body}"
    );
    assert!(
        warnings.contains("dropped 1 of 1 body: no body line holds it"),
        "{with_body}"
    );
    assert!(
        !with_body.to_string().contains("absentNeedle"),
        "{with_body}"
    );
}

/// A `matchString` a body line holds keeps the body as its hit lines (each
/// `N\t`-numbered by its line in the body) and states the whole body's size,
/// while the patches it misses are still disclosed.
#[tokio::test]
async fn match_string_held_by_a_body_line_keeps_the_body_hit_lines() {
    let server = MockServer::builder().start().await;
    let body = "Summary of the change\n\nthe presentNeedle line\n\nTesting notes";
    let mut row = pr(2);
    row["body"] = json!(body);
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/9"))
        .respond_with(ResponseTemplate::new(200).set_body_json(row))
        .mount(&server)
        .await;
    mount_file_batches(
        &server,
        vec![vec![
            rest_file("src/a.ts", Some("@@ -1 +1 @@\n-x\n+y"), 1, 1),
            rest_file("src/b.ts", Some("@@ -1 +1 @@\n-x\n+z"), 1, 1),
        ]],
        Duration::ZERO,
    )
    .await;
    let (status, data) = run_status(
        &server,
        json_fixture(
            r#"{
                "sections": ["body", "patches"],
                "matchString": ["presentNeedle"],
                "contextLines": {"before": 0, "after": 0}
            }"#,
        ),
    )
    .await;
    assert_eq!(status, "success", "{data}");
    let shown = &data["pullRequests"][0];
    let hit = body
        .lines()
        .position(|line| line.contains("presentNeedle"))
        .expect("needle line");
    assert_eq!(
        shown["body"],
        octocode_runtime_base::response::numbered::fixture_rows(&format!(
            "{}\t{}",
            hit + 1,
            body.lines().nth(hit).expect("hit line")
        )),
        "{data}"
    );
    assert_eq!(shown["fullBodyChars"], body.chars().count(), "{data}");
    let warnings = data["warnings"].to_string();
    assert!(warnings.contains("0 of 2"), "{data}");
    assert!(!warnings.contains("body line holds it"), "{data}");
}
