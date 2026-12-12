//! Huge patches: a file of hundreds of thousands of changed lines and a
//! one-megabyte single line. Every page stays near the page size, a hit
//! deep in the file shows on page 1 with its path and line, a long line is
//! served in character windows, and following only the one walk
//! (`next.nextPage`) delivers the rest exactly once. Every page reads the
//! whole patch again, so the walks are of patches some twenty pages long and
//! the largest ones are read for one page.
use super::*;

const PAGE: usize = 20_000;

/// A commit changing one file, `big.txt`, with `patch`.
async fn one_file_commit(server: &MockServer, patch: String, additions: usize) {
    let mut raw = commit_raw(HEAD, "huge");
    raw["parents"] = json!([{"sha":BASE}]);
    raw["files"] = json!([{"filename":"big.txt","status":"modified","additions":additions,
        "deletions":1,"patch":patch}]);
    mount_json(
        server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
}

/// Each page of the walk from `row`, in order, following only the row's
/// one walk.
async fn walk(server: &MockServer, row: Value, page: usize) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut queue = vec![row];
    while let Some(row) = queue.pop() {
        assert!(pages.len() < 400, "the walk ends");
        let data = read_with_budget(server, row, Some(page)).await;
        if let Some(call) = data.pointer("/next/nextPage") {
            let input = octocode_runtime_base::contracts::validate_saved(
                "ghGetHistoryItem",
                call["input"].clone(),
            )
            .expect("executable walk");
            let rows = input["queries"].as_array().expect("rows");
            queue.extend(rows.iter().rev().cloned());
        }
        pages.push(data);
    }
    pages
}

fn page_chars(data: &Value) -> usize {
    serde_json::to_string(data).map_or(0, |text| text.chars().count())
}

/// The text of `big.txt`'s patch rows on `page`.
fn patch_text(page: &Value) -> String {
    page["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|file| file["path"] == "big.txt" || file.get("path").is_none())
        .filter_map(|file| file["patch"].as_str())
        .collect()
}

#[tokio::test]
async fn a_hit_deep_in_a_huge_patch_is_on_page_one_with_its_line() {
    let server = MockServer::builder().start().await;
    let lines = 300_000;
    let mut patch = format!("@@ -1,1 +1,{lines} @@\n-old\n");
    for line in 1..=lines {
        if line == 250_000 {
            patch.push_str("+the needle line\n");
        } else {
            patch.push_str(&format!("+line {line}\n"));
        }
    }
    one_file_commit(&server, patch, lines).await;
    let first = read_with_budget(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,
            "matchString":["needle"]}),
        Some(PAGE),
    )
    .await;
    assert_history_page_contract(&first);
    assert!(page_chars(&first) <= 2 * PAGE, "{}", page_chars(&first));
    let file = &first["files"][0];
    assert_eq!(file["path"], "big.txt", "{first}");
    assert_eq!(first["commitSha"], HEAD, "{first}");
    assert!(
        file["patch"]
            .as_str()
            .is_some_and(|patch| patch.contains("250000 +the needle line")),
        "the hit and its new-side line: {file}"
    );
}

#[tokio::test]
async fn a_huge_patch_walks_in_bounded_pages_exactly_once() {
    let server = MockServer::builder().start().await;
    let lines = 20_000;
    let mut patch = format!("@@ -1,1 +1,{lines} @@\n-old\n");
    for line in 1..=lines {
        patch.push_str(&format!("+line {line}\n"));
    }
    one_file_commit(&server, patch, lines).await;
    let pages = walk(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,
            "sections":["patches"]}),
        PAGE,
    )
    .await;
    assert!(pages.len() > 10, "{} pages", pages.len());
    for page in &pages {
        assert!(page_chars(page) <= 2 * PAGE, "{}", page_chars(page));
    }
    let text = pages.iter().map(patch_text).collect::<String>();
    for line in [1, lines / 2, lines] {
        let added = format!("{line} +line {line}\n");
        assert_eq!(text.matches(&added).count(), 1, "line {line} once");
    }
    assert_eq!(text.matches(" +line ").count(), lines);
}

#[tokio::test]
async fn a_long_line_is_served_in_windows_exactly_once() {
    let row = json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,
        "sections":["patches"]});
    let patch = |long: usize| format!("@@ -1 +1 @@\n-old\n+{}\n", "x".repeat(long));
    // A megabyte of it is one bounded page and the call for the rest.
    let server = MockServer::builder().start().await;
    one_file_commit(&server, patch(1 << 20), 1).await;
    let first = read_with_budget(&server, row.clone(), Some(PAGE)).await;
    assert!(page_chars(&first) <= 2 * PAGE, "{}", page_chars(&first));
    assert!(first.pointer("/next/nextPage").is_some(), "{first}");
    let server = MockServer::builder().start().await;
    let long = 1 << 18;
    one_file_commit(&server, patch(long), 1).await;
    let pages = walk(&server, row, PAGE).await;
    assert!(pages.len() > 10, "{} pages", pages.len());
    assert_eq!(pages[0]["files"][0]["path"], "big.txt", "{}", pages[0]);
    for page in &pages {
        assert!(page_chars(page) <= 2 * PAGE, "{}", page_chars(page));
    }
    let text = pages.iter().map(patch_text).collect::<String>();
    assert_eq!(text.matches('x').count(), long);
    assert_eq!(text.matches("-old").count(), 1);
}
