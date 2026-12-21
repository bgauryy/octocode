//! The default and an explicit page of the same size must agree, regardless of batch width or selection.
use super::walk;
use crate::support::Workspace;
use serde_json::{Value, json};

/// The automatic page shared by all queries in the fixture runtime.
const WINDOW: usize = crate::support::FIXTURE_LIMITS.auto_page_chars;

fn utf16(value: &Value) -> usize {
    serde_json::to_string(value)
        .expect("serializes")
        .encode_utf16()
        .count()
}

/// `count` lines of about 50 rendered chars each (gutter included).
fn lines(file: usize, count: usize) -> String {
    (1..=count)
        .map(|line| format!("file {file} line {line}: a row of plain source text\n"))
        .collect()
}

/// How many lines of [`lines`] render about `chars` chars.
fn lines_for(chars: usize) -> usize {
    chars / 50
}

/// The source text row `index` read over `pages`, gutters stripped.
fn read(pages: &[Value], index: u64) -> String {
    pages
        .iter()
        .flat_map(|page| page["results"].as_array().into_iter().flatten())
        .filter(|row| row["index"] == index)
        .filter_map(|row| row["data"]["content"].as_str())
        .flat_map(|content| content.split_inclusive('\n'))
        .map(|line| {
            octocode_runtime_base::response::numbered::numbered_row(line)
                .expect("numbered")
                .text
        })
        .collect()
}

/// Lines row `index` shows on `page`.
fn shown(page: &Value, index: u64) -> usize {
    page["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["index"] == index)
        .filter_map(|row| row["data"]["content"].as_str())
        .map(|content| content.lines().count())
        .sum()
}

#[tokio::test]
async fn a_batch_shares_one_automatic_page() {
    let workspace = Workspace::new();
    let files = 5;
    let texts = (0..files)
        .map(|file| lines(file, lines_for(WINDOW * 3 / 4)))
        .collect::<Vec<_>>();
    for (file, text) in texts.iter().enumerate() {
        workspace.write(&format!("auto/f{file}.txt"), text);
    }
    let queries = (0..files)
        .map(|file| json!({"path": format!("auto/f{file}.txt")}))
        .collect::<Vec<_>>();
    let runtime = workspace.runtime(&super::persistent());
    let batch = walk(&runtime, "localFetch", json!({ "queries": queries })).await;
    assert!(batch.len() > 1);
    for page in &batch {
        assert!(utf16(page) <= WINDOW);
    }
    for (index, text) in texts.iter().enumerate() {
        let index = u64::try_from(index).expect("index");
        assert_eq!(read(&batch, index), *text, "row {index} whole");
    }
    let paged = walk(
        &runtime,
        "localFetch",
        json!({ "queries": queries, "responseChars": WINDOW }),
    )
    .await;
    assert_eq!(
        paged.len(),
        batch.len(),
        "explicit and automatic page counts"
    );
    for (at, page) in paged.iter().enumerate() {
        assert!(utf16(page) <= WINDOW, "page {at}: {} chars", utf16(page));
    }
    for (index, text) in texts.iter().enumerate() {
        let index = u64::try_from(index).expect("index");
        assert_eq!(read(&paged, index), *text, "row {index} over the pages");
    }
    runtime.close().await;
}

#[tokio::test]
async fn every_row_advances_within_the_shared_budget() {
    let workspace = Workspace::new();
    let files = 3;
    let texts = (0..files)
        .map(|file| lines(file, lines_for(WINDOW * 5 / 2)))
        .collect::<Vec<_>>();
    for (file, text) in texts.iter().enumerate() {
        workspace.write(&format!("share/f{file}.txt"), text);
    }
    let queries = (0..files)
        .map(|file| json!({"path": format!("share/f{file}.txt")}))
        .collect::<Vec<_>>();
    let runtime = workspace.runtime(&super::persistent());
    let batch = walk(&runtime, "localFetch", json!({ "queries": queries })).await;
    for (index, query) in queries.iter().enumerate() {
        let alone = walk(&runtime, "localFetch", json!({ "queries": [query] })).await;
        assert!(alone.len() > 1, "row {index} reads on alone");
        let index = u64::try_from(index).expect("index");
        assert!(shown(&batch[0], index) > 0);
        assert!(shown(&batch[0], index) < shown(&alone[0], 0));
        assert_eq!(read(&batch, index), read(&alone, 0), "row {index}");
        assert_eq!(
            read(&batch, index),
            texts[usize::try_from(index).expect("row")]
        );
    }
    runtime.close().await;
}

#[tokio::test]
async fn a_bounded_range_pages_like_a_whole_file() {
    let workspace = Workspace::new();
    let range = lines_for(WINDOW * 3 / 2);
    workspace.write("two/source.txt", lines(0, range * 4));
    workspace.write("two/whole.txt", lines(1, range));
    let runtime = workspace.runtime(&super::persistent());
    let ranged = |end: usize| json!({"path": "two/source.txt", "ranges": [{"startLine": 1, "endLine": end}]});
    let whole = walk(&runtime, "localFetch", json!({"queries": [ranged(range)]})).await;
    assert!(whole.len() > 1);
    assert!(whole.iter().all(|page| utf16(page) <= WINDOW));
    assert_eq!(read(&whole, 0), lines(0, range));
    let unbounded = walk(
        &runtime,
        "localFetch",
        json!({"queries": [{"path": "two/whole.txt"}]}),
    )
    .await;
    assert!(unbounded.len() > 1, "a whole file keeps the one-page rule");
    assert!(utf16(&unbounded[0]) <= WINDOW);
    assert_eq!(read(&unbounded, 0), lines(1, range));
    let long = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged(range * 2)]}),
    )
    .await;
    assert!(long.len() > 2, "a longer range needs additional pages");
    assert!(utf16(&long[0]) <= WINDOW, "{} chars", utf16(&long[0]));
    assert_eq!(read(&long, 0), lines(0, range * 2));
    let explicit = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged(range)], "responseChars": WINDOW}),
    )
    .await;
    assert_eq!(explicit.len(), whole.len());
    assert!(utf16(&explicit[0]) <= WINDOW);
    assert_eq!(read(&explicit, 0), lines(0, range));
    runtime.close().await;
}

#[tokio::test]
async fn bounded_ranges_share_one_batch_window() {
    let workspace = Workspace::new();
    let range = lines_for(WINDOW * 3 / 2);
    workspace.write("batch/a.txt", lines(0, range * 3));
    workspace.write("batch/b.txt", lines(1, range * 3));
    let runtime = workspace.runtime(&super::persistent());
    let ranged = |path: &str| json!({"path": path, "ranges": [{"startLine": 1, "endLine": range}]});
    let pages = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged("batch/a.txt"), ranged("batch/b.txt")]}),
    )
    .await;
    assert!(pages.len() > 1);
    assert!(pages.iter().all(|page| utf16(page) <= WINDOW));
    assert_eq!(read(&pages, 0), lines(0, range));
    assert_eq!(read(&pages, 1), lines(1, range));
    let mixed = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged("batch/a.txt"), {"path": "batch/b.txt"}]}),
    )
    .await;
    assert!(mixed.len() > 1, "a mixed batch shares one page budget");
    assert!(utf16(&mixed[0]) <= WINDOW);
    assert_eq!(read(&mixed, 0), lines(0, range));
    assert_eq!(read(&mixed, 1), lines(1, range * 3));
    runtime.close().await;
}
