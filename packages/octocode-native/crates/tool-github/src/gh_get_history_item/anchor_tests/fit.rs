//! Patch windows are cut in the unit the response page is counted in: a
//! commit row whose published reply fits its page arrives whole, in one
//! page, and every window's row, as published, fits its page, so automatic
//! paging never splits it into row parts.
use super::*;
use octocode_runtime_base::response::read_share::row_window;
use octocode_runtime_base::test_support::staged_response_at;

/// A patch of `lines` changed lines whose text escapes in JSON (quotes,
/// backslashes and the numbered view's tabs).
fn escaping_patch(tag: &str, lines: usize) -> String {
    let body = (1..=lines)
        .map(|n| format!("+    let {tag}_{n} = format!(\"{{}}\\\\t{{}}\", \"{tag}\", {n});"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("@@ -0,0 +1,{lines} @@\n{body}")
}

async fn serve_commit(server: &MockServer, lines: usize) {
    let mut raw = commit_raw(HEAD, "change both files");
    raw["files"] = json!([
        {"filename":"src/a.rs","status":"modified","additions":lines,"deletions":0,
         "patch":escaping_patch("a", lines)},
        {"filename":"src/b.rs","status":"modified","additions":lines,"deletions":0,
         "patch":escaping_patch("b", lines)},
    ]);
    mount_json(
        server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
}

fn patch_query() -> Value {
    json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,"sections":["patches"]})
}

/// The reply one call of `data` answers with at a `page`-char page.
fn reply(data: &Value, page: usize) -> Value {
    staged_response_at(ToolId::GhGetHistoryItem, vec![data.clone()], page)
}

fn chars(value: &Value) -> usize {
    octocode_engine::json_size::utf16_units(value).expect("size")
}

/// The commit's reply as one page holds it whole, and its size.
async fn whole_reply(server: &MockServer) -> (Value, usize) {
    let whole = read_with_budget(server, patch_query(), Some(1 << 20)).await;
    assert!(whole.pointer("/next/nextPage").is_none(), "{whole}");
    let size = chars(&reply(&whole, 1 << 20));
    (whole, size)
}

/// A commit whose reply, as published, is exactly its page arrives whole:
/// no patch is cut and the reply needs no second page.
#[tokio::test]
async fn a_patch_reply_that_fits_its_page_arrives_whole() {
    let server = MockServer::builder().start().await;
    // Patches that are most of the reply: a window that counts characters,
    // or keeps a fixed share of the page for the rest, cuts them.
    serve_commit(&server, 600).await;
    let (whole, page) = whole_reply(&server).await;
    let share = row_window(ToolId::GhGetHistoryItem, page, 1);
    let data = read_with_budget(&server, patch_query(), Some(share)).await;
    assert!(
        data.pointer("/next/nextPage").is_none(),
        "a {page}-char reply cut at a {page}-char page: {}",
        data["sectionPagination"]
    );
    assert_eq!(data["files"], whole["files"]);
    let served = reply(&data, page);
    assert!(served.get("next").is_none(), "one page: {served}");
    assert!(chars(&served) <= page, "{} > {page}", chars(&served));
}

/// A commit whose patches outgrow the page: each patch window's row, as
/// published, fits the page (no row part), and the walk of `next.patches`
/// delivers every patch line once.
#[tokio::test]
async fn every_patch_window_fits_its_page_as_published() {
    let server = MockServer::builder().start().await;
    serve_commit(&server, 60).await;
    let (whole, size) = whole_reply(&server).await;
    for page in [size / 2, size * 3 / 4, size - 1] {
        let share = row_window(ToolId::GhGetHistoryItem, page, 1);
        let mut query = patch_query();
        let mut patches = std::collections::BTreeMap::<String, String>::new();
        for windows in 1.. {
            assert!(windows < 50, "{page}: the walk ends");
            let data = read_with_budget(&server, query.clone(), Some(share)).await;
            let served = reply(&data, page);
            assert!(
                served["results"][0].get("rowPart").is_none() && served.get("next").is_none(),
                "{page}: window {windows} splits: {} chars",
                published_chars(&data)
            );
            for file in data["files"].as_array().into_iter().flatten() {
                let path = file["path"].as_str().expect("path").to_owned();
                patches
                    .entry(path)
                    .or_default()
                    .push_str(file["patch"].as_str().unwrap_or_default());
            }
            let Some(next) = data.pointer("/next/nextPage/input") else {
                break;
            };
            query =
                octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next.clone())
                    .expect("executable patch continuation")["queries"][0]
                    .clone();
        }
        for file in whole["files"].as_array().into_iter().flatten() {
            let path = file["path"].as_str().expect("path");
            assert_eq!(
                patches.get(path).map(String::as_str),
                file["patch"].as_str(),
                "{page}: {path} whole, once"
            );
        }
    }
}

fn published_chars(data: &Value) -> usize {
    octocode_runtime_base::response::read_share::published_row_chars(ToolId::GhGetHistoryItem, data)
}

/// A pull request's patch windows fit their page the same way: its row is
/// shaped again from what it loaded (no request) until it fits, and the walk
/// of `next.patches` delivers every patch line once.
#[tokio::test]
async fn every_pull_request_patch_window_fits_its_page_as_published() {
    let server = MockServer::builder().start().await;
    let lines = 60;
    let files = json!([
        {"filename":"src/a.rs","status":"modified","additions":lines,"deletions":0,
         "patch":escaping_patch("a", lines)},
        {"filename":"src/b.rs","status":"modified","additions":lines,"deletions":0,
         "patch":escaping_patch("b", lines)},
    ]);
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({"number":1,"title":"Fix","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD,"ref":"fix"},"base":{"sha":BASE,"ref":"main"},
            "changed_files":2,"additions":2 * lines,"deletions":0,
            "created_at":"2024-01-01T00:00:00Z"}),
    )
    .await;
    mount_json(&server, "/api/v3/repos/o/r/pulls/1/files", 200, files).await;
    let pull_query =
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,"sections":["patches"]});
    let whole = read_with_budget(&server, pull_query.clone(), Some(1 << 20)).await;
    let size = chars(&reply(&whole, 1 << 20));
    let pr = |data: &Value| data["pullRequests"][0].clone();
    assert!(pr(&whole).pointer("/next/nextPage").is_none(), "{whole}");
    for page in [size / 2, size * 3 / 4, size - 1] {
        let share = row_window(ToolId::GhGetHistoryItem, page, 1);
        let mut query = pull_query.clone();
        let mut patches = std::collections::BTreeMap::<String, String>::new();
        for windows in 1.. {
            assert!(windows < 50, "{page}: the walk ends");
            let data = read_with_budget(&server, query.clone(), Some(share)).await;
            let served = reply(&data, page);
            assert!(
                served["results"][0].get("rowPart").is_none() && served.get("next").is_none(),
                "{page}: window {windows} splits: {} chars",
                published_chars(&data)
            );
            for file in pr(&data)["files"].as_array().into_iter().flatten() {
                let path = file["path"].as_str().expect("path").to_owned();
                patches
                    .entry(path)
                    .or_default()
                    .push_str(file["patch"].as_str().unwrap_or_default());
            }
            let Some(next) = pr(&data).pointer("/next/nextPage/input").cloned() else {
                break;
            };
            query = octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next)
                .expect("executable patch continuation")["queries"][0]
                .clone();
        }
        for file in pr(&whole)["files"].as_array().into_iter().flatten() {
            let path = file["path"].as_str().expect("path");
            assert_eq!(
                patches.get(path).map(String::as_str),
                file["patch"].as_str(),
                "{page}: {path} whole, once"
            );
        }
    }
}
