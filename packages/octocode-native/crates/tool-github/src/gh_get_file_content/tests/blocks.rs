//! The O4 retest through the GitHub read: each of the 17 `ranges` reads
//! names the declarations it leaves partly unread, and the reads it offers
//! (saved continued work, `next.readSpans`) return their unread lines at
//! the read commit, once, and end.
use super::*;
use octocode_tools_shared::test_support::blocks::{Shapes, Walked, lines_of};
use std::collections::BTreeSet;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// Reads one walk takes at most: the first, its remainders and their pages.
const WALK_READS: usize = 64;

async fn provider_of(text: &str) -> (MockServer, GitHubProvider) {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/app.ts",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(text)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    (server, provider)
}

fn shown(result: &GhGetFileContentResult) -> BTreeSet<usize> {
    lines_of(
        result
            .file
            .content
            .source_line_ranges
            .iter()
            .map(|range| (range.start, range.end)),
    )
}

/// The row of every GitHub file read `result` offers: continued work and
/// related reads alike.
fn offered(result: &GhGetFileContentResult) -> Vec<Value> {
    result
        .file
        .calls
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|calls| calls.values())
        .filter(|call| call["tool"] == "ghGetFileContent")
        .flat_map(|call| call["input"]["queries"].as_array().unwrap().iter().cloned())
        .collect()
}

#[tokio::test]
async fn every_rated_read_discloses_and_its_reads_end() {
    let shapes = Shapes::new();
    let (_server, provider) = provider_of(&shapes.text).await;
    for case in shapes.cases() {
        let ranges: Vec<Value> = case
            .ranges
            .iter()
            .map(|&(start, end)| json!({"startLine": start, "endLine": end}))
            .collect();
        let first = read(
            &provider,
            json!({"owner":"a","repo":"b","path":"app.ts","ref":SHA,"ranges":ranges}),
        )
        .await;
        let mut pending = offered(&first);
        let mut later = Vec::new();
        while let Some(row) = pending.pop() {
            assert!(
                later.len() < WALK_READS,
                "{}: the walk never ends",
                case.name
            );
            assert_eq!(row["ref"], SHA, "{}: {row}", case.name);
            let page = read(&provider, row).await;
            later.push(shown(&page));
            pending.extend(offered(&page));
        }
        shapes.check(
            &case,
            &Walked {
                first: &shown(&first),
                warnings: &first.file.content.warnings,
                later: &later,
            },
        );
    }
}

/// The published row carries the remainder as continued work on the row
/// (`next.readSpans`, which publication saves behind a cursor), not as a
/// fresh related read that would name the shown lines back.
#[tokio::test]
async fn the_remainder_is_published_as_the_rows_continued_work() {
    let shapes = Shapes::new();
    let (_server, provider) = provider_of(&shapes.text).await;
    let process = shapes.span("process");
    let data = run_default(
        &provider,
        json!({"owner":"a","repo":"b","path":"app.ts","ref":SHA,
            "ranges":[{"startLine": process.0 + 15, "endLine": process.1}]}),
    )
    .await
    .expect("a read")
    .data;
    let remainder = &data["next"]["readSpans"];
    assert_eq!(remainder["kind"], "continue", "{data}");
    assert_eq!(remainder["tool"], "ghGetFileContent", "{data}");
    let row = &remainder["input"]["queries"][0];
    assert_eq!(row["ref"], SHA, "{data}");
    assert!(row["readProgress"].is_object(), "{data}");
    assert!(data.get("related").is_none(), "{data}");
}
