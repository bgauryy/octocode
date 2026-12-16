//! The automatic page: a call that names no `responseChars` gets one
//! automatic page per query (`page_model::automatic_page`), so a batch
//! returns what its queries would return as separate calls, without a turn
//! each; an explicit `responseChars` stays the size of one reply page. A
//! reply bounded by its own requests that fits two automatic pages arrives
//! whole (`page_model::bounded_page`); an unbounded read (a whole file)
//! keeps the one-page rule. Every remainder still continues through `next`.
use super::walk;
use crate::support::Workspace;
use octocode_runtime_base::response::page_model::{automatic_page, bounded_page};
use serde_json::{Value, json};

/// The automatic page of one query in the fixture runtime.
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

/// Five whole files, each of which one automatic page holds whole, read in
/// one batch: the batch's automatic page is one page per query, so the
/// reply holds every file whole in one call, more than one query's page; the
/// same batch at an explicit `responseChars` of one page pages as before.
#[tokio::test]
async fn a_batch_without_response_chars_shares_one_automatic_page_per_query() {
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
    assert_eq!(batch.len(), 1, "one call reads every file: {batch:?}");
    let chars = utf16(&batch[0]);
    assert!(
        chars > WINDOW && chars <= automatic_page(WINDOW, files),
        "the reply ({chars} chars) uses the batch's {files} automatic pages"
    );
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
    assert!(paged.len() > 1, "an explicit page is one reply page");
    for (at, page) in paged.iter().enumerate() {
        assert!(utf16(page) <= WINDOW, "page {at}: {} chars", utf16(page));
    }
    for (index, text) in texts.iter().enumerate() {
        let index = u64::try_from(index).expect("index");
        assert_eq!(read(&paged, index), *text, "row {index} over the pages");
    }
    runtime.close().await;
}

/// No row of a batch reads less on its first page than it reads alone: each
/// query brings its own automatic page, and the rows still share it like
/// water. Walking the batch reads every row exactly as alone.
#[tokio::test]
async fn no_row_of_a_batch_reads_less_than_it_reads_alone() {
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
        assert!(
            shown(&batch[0], index) >= shown(&alone[0], 0),
            "row {index}: {} lines in the batch's first reply, {} alone",
            shown(&batch[0], index),
            shown(&alone[0], 0)
        );
        assert_eq!(read(&batch, index), read(&alone, 0), "row {index}");
        assert_eq!(
            read(&batch, index),
            texts[usize::try_from(index).expect("row")]
        );
    }
    runtime.close().await;
}

/// A line range bounded by the request that fits two automatic pages
/// arrives whole in one reply; the same lines read as a whole file (an
/// unbounded read), a range past two pages, or the range at an explicit
/// `responseChars` keep the one-page rule and continue through `next`.
#[tokio::test]
async fn a_bounded_range_within_two_pages_arrives_whole() {
    let workspace = Workspace::new();
    let range = lines_for(WINDOW * 3 / 2);
    workspace.write("two/source.txt", lines(0, range * 4));
    workspace.write("two/whole.txt", lines(1, range));
    let runtime = workspace.runtime(&super::persistent());
    let ranged = |end: usize| json!({"path": "two/source.txt", "ranges": [{"startLine": 1, "endLine": end}]});
    let whole = walk(&runtime, "localFetch", json!({"queries": [ranged(range)]})).await;
    assert_eq!(
        whole.len(),
        1,
        "a bounded range within two pages: {whole:?}"
    );
    let chars = utf16(&whole[0]);
    assert!(
        chars > WINDOW && chars <= bounded_page(WINDOW),
        "{chars} chars"
    );
    assert!(whole[0]["results"][0].get("rowPart").is_none());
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
    assert!(long.len() > 1, "a range past two pages pages");
    assert!(utf16(&long[0]) <= WINDOW, "{} chars", utf16(&long[0]));
    assert_eq!(read(&long, 0), lines(0, range * 2));
    let explicit = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged(range)], "responseChars": WINDOW}),
    )
    .await;
    assert!(explicit.len() > 1, "an explicit page is one reply page");
    assert!(utf16(&explicit[0]) <= WINDOW);
    assert_eq!(read(&explicit, 0), lines(0, range));
    runtime.close().await;
}

/// Bounded ranges batched share the batch's two automatic pages: two ranges
/// of a page and a half each arrive whole in one reply. A whole file beside
/// one keeps the batch to its one-page rule.
#[tokio::test]
async fn bounded_ranges_in_a_batch_fill_two_automatic_pages() {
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
    assert_eq!(pages.len(), 1, "both ranges whole: {pages:?}");
    assert!(utf16(&pages[0]) <= bounded_page(automatic_page(WINDOW, 2)));
    assert_eq!(read(&pages, 0), lines(0, range));
    assert_eq!(read(&pages, 1), lines(1, range));
    let mixed = walk(
        &runtime,
        "localFetch",
        json!({"queries": [ranged("batch/a.txt"), {"path": "batch/b.txt"}]}),
    )
    .await;
    assert!(mixed.len() > 1, "a whole file keeps the batch to one page");
    assert!(utf16(&mixed[0]) <= automatic_page(WINDOW, 2));
    assert_eq!(read(&mixed, 0), lines(0, range));
    assert_eq!(read(&mixed, 1), lines(1, range * 3));
    runtime.close().await;
}
