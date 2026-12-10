//! A line page fills the response window it is given. The transport walk's
//! source (1,500 short Unicode lines at `responseChars: 900`) pages so that
//! each page stops only where its next line would not fit the window, never
//! splits a row, and every line arrives once, in order.
use super::walk;
use crate::support::Workspace;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

const WINDOW: usize = 900;

fn utf16(value: &Value) -> usize {
    serde_json::to_string(value)
        .expect("serializes")
        .encode_utf16()
        .count()
}

/// Response chars the pager measured of the calls `page` serves: each call's
/// `kind` (`"kind":"continue",`), which the response drops once the page is
/// cut, so a served page can end that much short of its window.
fn dropped_kinds(page: &Value) -> usize {
    let mut chars = 0;
    octocode_runtime_base::response::continuations::visit_calls(
        octocode_runtime_base::id::ToolId::LocalFetch,
        page,
        &mut |_, path| {
            let kind = if path.iter().any(|key| key == "related") {
                "related"
            } else {
                "continue"
            };
            chars += format!("\"kind\":\"{kind}\",").len();
        },
    )
    .expect("declared calls");
    chars
}

/// Response chars one source line takes as a page counts it: its JSON text
/// and the widest gutter (`<line>\t`, the tab escaped) of a source of `total`
/// lines.
fn counted(line: &str, total: usize) -> usize {
    let text = serde_json::to_string(line).expect("serializes");
    text.encode_utf16().count() - 2 + total.to_string().len() + 2
}

#[tokio::test]
async fn a_line_page_fills_its_window_up_to_the_line_that_does_not_fit() {
    let workspace = Workspace::new();
    let total = 1500;
    let body = (1..=total)
        .map(|line| format!("line {line}: immutable 界😀 evidence\n"))
        .collect::<String>();
    let lines = body.split_inclusive('\n').collect::<Vec<_>>();
    workspace.write("source.txt", &body);
    let runtime = workspace.runtime(&super::persistent());
    let pages = walk(
        &runtime,
        "localFetch",
        json!({"queries":[{"path":"source.txt"}],"responseChars":WINDOW}),
    )
    .await;
    let mut read = Vec::new();
    let (mut least, mut most) = (usize::MAX, 0);
    for (at, page) in pages.iter().enumerate() {
        let chars = utf16(page);
        assert!(chars <= WINDOW, "page {at}: {chars} chars: {page}");
        assert!(page.get("oversized").is_none(), "page {at}: {page}");
        let row = &page["results"][0];
        assert!(row.get("rowPart").is_none(), "page {at} splits its row");
        let content = row["data"]["content"].as_str().expect("content");
        // The page as the reader counts it: each line at the widest gutter,
        // each call with the kind the pager measured, and the row as a
        // cursor's page shows it. The first response to the
        // fresh request drops the `path` that echoes its query after the
        // reader measured the row, so it keeps that room unused; a page read
        // through a cursor keeps its `path` and fills its window exactly.
        let mut shown = 0;
        let mut counted_chars = chars + dropped_kinds(page);
        if at == 0 {
            assert!(row["data"].get("path").is_none(), "{page}");
            counted_chars += utf16(&json_fixture(r#"{"path": "source.txt"}"#)) - 1;
        } else {
            assert_eq!(row["data"]["path"], "source.txt", "{page}");
        }
        for numbered in content.split_inclusive('\n') {
            let row = octocode_runtime_base::response::numbered::numbered_row(numbered)
                .expect("numbered");
            counted_chars += total.to_string().len() - row.line.to_string().len();
            read.push(row.text.to_owned());
            shown += 1;
        }
        if at + 1 < pages.len() {
            least = least.min(chars);
            most = most.max(chars);
            let next = lines[read.len()];
            assert!(
                counted_chars + counted(next, total) > WINDOW,
                "page {at} stops with room for its next line: {chars} chars ({counted_chars} counted), {shown} lines, next {} chars, window {WINDOW}",
                counted(next, total)
            );
        }
    }
    assert_eq!(
        read,
        body.lines()
            .map(|line| format!("{line}\n"))
            .collect::<Vec<_>>()
    );
    eprintln!(
        "fill: {} pages, inner pages {least}..={most} chars of {WINDOW}",
        pages.len()
    );
    runtime.close().await;
}

/// A reply that fits its window as a fresh request publishes it, the fields
/// that repeat its queries dropped (each row's `path` here), arrives whole:
/// the echoes its first page drops never split it.
#[tokio::test]
async fn a_reply_that_fits_its_window_as_published_arrives_whole() {
    let workspace = Workspace::new();
    let paths = (0..4)
        .map(|n| format!("the_source_file_with_a_long_descriptive_name_{n}.txt"))
        .collect::<Vec<_>>();
    for path in &paths {
        workspace.write(path, "evidence line of the source\n".repeat(20));
    }
    let queries = paths
        .iter()
        .map(|path| json!({"path": path}))
        .collect::<Vec<_>>();
    let runtime = workspace.runtime(&super::persistent());
    let whole = walk(
        &runtime,
        "localFetch",
        json!({"queries": queries, "responseChars": 100_000}),
    )
    .await;
    assert_eq!(whole.len(), 1, "{whole:?}");
    let published = utf16(&whole[0]);
    let pages = walk(
        &runtime,
        "localFetch",
        json!({"queries": queries, "responseChars": published}),
    )
    .await;
    assert_eq!(
        pages.len(),
        1,
        "a reply of {published} chars splits at a {published}-char window: {pages:?}"
    );
    assert_eq!(pages[0]["results"], whole[0]["results"]);
    runtime.close().await;
}

/// Rows that fill a fresh request's page together and read on all stay on
/// that page: the room they take for the fields its first page drops (each
/// row's `path`) never pushes one of them to the next page.
#[tokio::test]
async fn rows_that_read_on_all_stay_on_the_first_page() {
    let workspace = Workspace::new();
    // Each path is longer than the one page walk the rows share, so the
    // room the rows take for their dropped paths exceeds every other slack.
    let directory = "a_directory_with_a_long_descriptive_name/".repeat(5);
    let paths = (0..3)
        .map(|n| format!("{directory}the_source_file_{n}.txt"))
        .collect::<Vec<_>>();
    for path in &paths {
        workspace.write(path, "evidence line of the source\n".repeat(200));
    }
    let queries = paths
        .iter()
        .map(|path| json!({"path": path}))
        .collect::<Vec<_>>();
    let runtime = workspace.runtime(&super::persistent());
    let window = 3_000;
    let pages = walk(
        &runtime,
        "localFetch",
        json!({"queries": queries, "responseChars": window}),
    )
    .await;
    let first = &pages[0];
    assert!(utf16(first) <= window, "{} chars", utf16(first));
    let rows = first["results"].as_array().expect("rows");
    assert_eq!(
        rows.len(),
        paths.len(),
        "every row is on the first page: {first}"
    );
    for row in rows {
        assert!(row.get("rowPart").is_none(), "{row}");
        assert!(
            row["data"]["content"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{row}"
        );
    }
    runtime.close().await;
}

/// A localSearch page fills the caller's `responseChars`, walked or ranked:
/// a five times wider window takes fewer calls for the same hits, each
/// page fits its window, and either walk reads every hit once.
#[tokio::test]
async fn a_search_page_follows_the_callers_response_chars() {
    let workspace = Workspace::new();
    let (files, lines) = (8, 30);
    for file in 0..files {
        workspace.write(
            &format!("src/f{file}.txt"),
            (1..=lines)
                .map(|line| format!("needle file {file} line {line} evidence\n"))
                .collect::<String>(),
        );
    }
    let runtime = workspace.runtime(&super::persistent());
    for sort in ["traversal", "path"] {
        let mut calls = Vec::new();
        for window in [6_000usize, 30_000] {
            let pages = walk(
                &runtime,
                "localSearch",
                json!({"queries": [{"path": "src", "matchString": ["needle"],
                    "sort": {"by": sort, "order": "asc"}}],
                    "responseChars": window}),
            )
            .await;
            let mut seen = std::collections::BTreeSet::new();
            for (at, page) in pages.iter().enumerate() {
                assert!(utf16(page) <= window, "{sort} {window} page {at}: {page}");
                super::collect_hits(page, &mut seen);
            }
            assert_eq!(seen.len(), files * lines, "{sort} {window}");
            calls.push(pages.len());
        }
        assert!(
            calls[1] < calls[0],
            "{sort}: calls at 6,000 and 30,000: {calls:?}"
        );
    }
    runtime.close().await;
}
