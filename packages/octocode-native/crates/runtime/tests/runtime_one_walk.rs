//! One loop reads everything a request asked for: run `responsePagination.next`,
//! else the `next.nextPage` a whole response carries, until neither remains.
//! Rows, split or not, batched or not, never need a second handle.
use crate::support::{Run as _, Workspace};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

mod automatic;
mod channels;
mod fill;
mod row_parts;
mod shares;

const STORAGE: [(&str, &str); 1] = [("OCTOCODE_STORAGE_MODE", "persistent")];

fn persistent() -> Vec<(&'static str, String)> {
    STORAGE
        .iter()
        .map(|(key, value)| (*key, (*value).to_owned()))
        .collect()
}

/// Every issued `next.nextPage` under `value`.
fn row_walks(value: &Value, found: &mut Vec<Value>) {
    match value {
        Value::Object(object) => {
            if let Some(call) = object.get("next").and_then(|next| next.get("nextPage")) {
                found.push(call.clone());
            }
            object.values().for_each(|child| row_walks(child, found));
        }
        Value::Array(items) => items.iter().for_each(|child| row_walks(child, found)),
        _ => {}
    }
}

/// The call a reader runs next: the reply's one `next`, which continues every
/// unfinished row. No row carries a page walk of its own, and a reply
/// without `next` is the end of the walk.
fn the_next_calls(output: &Value) -> Vec<Value> {
    let mut walks = Vec::new();
    row_walks(&output["results"], &mut walks);
    assert!(
        walks.is_empty(),
        "a row carries its own page walk; the reply's next is the one walk: {output}"
    );
    output
        .get("next")
        .map(|call| call["input"].clone())
        .into_iter()
        .collect()
}

/// `(index, line)` of every hit on one page, each read once.
fn collect_hits(output: &Value, seen: &mut BTreeSet<(u64, String, u64)>) {
    let output = &crate::support::hit_objects(output);
    for row in output["results"].as_array().into_iter().flatten() {
        let index = row["index"].as_u64().expect("index");
        for file in row["data"]["files"].as_array().into_iter().flatten() {
            for hit in file["matches"].as_array().into_iter().flatten() {
                let at = (
                    index,
                    file["path"].as_str().unwrap_or_default().to_owned(),
                    hit["line"].as_u64().expect("line"),
                );
                assert!(seen.insert(at.clone()), "read twice: {at:?}");
            }
        }
    }
}

/// Walk `start` with the one loop; returns every page's output.
async fn walk(
    runtime: &octocode_native::runtime::ToolRuntime,
    tool: &str,
    start: Value,
) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut queue = std::collections::VecDeque::from([start]);
    while let Some(input) = queue.pop_front() {
        assert!(pages.len() < 200, "the walk terminates");
        let output: Value = (*runtime
            .run(format!("walk-{}", pages.len()), tool.into(), input)
            .await
            .unwrap_or_else(|error| panic!("page {}: {error:?}", pages.len()))
            .structured_content)
            .clone();
        octocode_runtime_base::contracts::validate_output(tool, &output).expect("output contract");
        octocode_runtime_base::test_support::checks::assert_one_completion_rule(tool, &output);
        queue.extend(the_next_calls(&output));
        pages.push(output);
    }
    pages
}

/// Hits in the long file: more than the largest `responseChars` below holds.
const LONG: usize = 600;

fn numbered(file: usize, lines: usize) -> String {
    (1..=lines)
        .map(|line| format!("needle file {file} line {line} {}\n", "padding ".repeat(4)))
        .collect()
}

/// A file whose hits span pages states no `hasMore` of its own: the reply's
/// `next` says more follows, and the walk reads every hit of every file
/// exactly once, split or not.
#[tokio::test]
async fn a_file_spanning_pages_is_read_once_through_the_replys_next() {
    let workspace = Workspace::new();
    workspace.write("docs/long.txt", numbered(0, LONG));
    workspace.write("docs/short.txt", numbered(1, 3));
    let runtime = workspace.runtime(&[]);
    for response_chars in [1500, 20_000] {
        let pages = walk(
            &runtime,
            "localSearch",
            json!({"queries": [{"rgCommand": "rg -i needle docs"}],
                "responseChars": response_chars}),
        )
        .await;
        assert!(pages.len() > 1, "the search pages: {pages:?}");
        let mut read = std::collections::BTreeMap::<String, Vec<u64>>::new();
        for page in &pages {
            let page = crate::support::hit_objects(page);
            for file in page["results"][0]["data"]["files"]
                .as_array()
                .into_iter()
                .flatten()
            {
                assert!(
                    file.pointer("/pagination/hasMore").is_none(),
                    "a file states no walk of its own: {file}"
                );
                let lines = read
                    .entry(file["path"].as_str().expect("path").to_owned())
                    .or_default();
                lines.extend(
                    file["matches"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|hit| hit["line"].as_u64()),
                );
            }
        }
        assert_eq!(read["docs/long.txt"], (1..=LONG as u64).collect::<Vec<_>>());
        assert_eq!(read["docs/short.txt"], (1..=3).collect::<Vec<_>>());
    }
    runtime.close().await;
}

/// A row whose page outgrows the reply is cut into parts, and the reply's
/// `next` after its final part reads the row's next page: the walk reads
/// the file once. (A search page is cut at a whole hit by its walk, so its
/// rows do not split; a read's line shorter than a byte page is read whole
/// and split into parts, [`crate::support::display`].)
#[tokio::test]
async fn the_final_part_of_a_split_row_carries_the_rows_next_page() {
    let workspace = Workspace::new();
    let short = |n: usize| format!("short line {n:02}\n");
    let body = (0..20).map(short).collect::<String>()
        + &crate::support::display::line()
        + &(20..40).map(short).collect::<String>();
    workspace.write("docs/mixed.txt", &body);
    let runtime = workspace.runtime(&[]);
    let pages = walk(
        &runtime,
        crate::support::display::TOOL,
        json_fixture(r#"{"queries": [{"path": "docs/mixed.txt"}], "responseChars": 1500}"#),
    )
    .await;
    let text = crate::support::display::joined_content(&pages, 0);
    assert_eq!(
        crate::support::display::tokens_in(&text),
        crate::support::display::every_token(),
        "the long line once"
    );
    for n in 0..40 {
        let line = short(n);
        assert_eq!(
            text.matches(line.trim_end()).count(),
            1,
            "{line} once: {text}"
        );
    }
    let finals = pages
        .iter()
        .enumerate()
        .filter(|(_, page)| {
            let part = &page["results"][0]["rowPart"];
            part["part"].as_u64() > Some(1) && part["part"] == part["of"]
        })
        .collect::<Vec<_>>();
    assert!(!finals.is_empty(), "a split row");
    for (at, page) in finals {
        assert_eq!(
            page.get("next").is_some(),
            at + 1 < pages.len(),
            "the final part carries the row's next page: {page}"
        );
    }
    for page in &pages {
        let block = &page;
        assert!(block.get("page").is_none() && block.get("totalPages").is_none());
    }
    runtime.close().await;
}

#[tokio::test]
async fn a_whole_read_over_the_automatic_page_says_it_reads_on() {
    let workspace = Workspace::new();
    let body = (1..=2000)
        .map(|line| format!("line {line} {}\n", "text \"quoted\" ".repeat(6)))
        .collect::<String>();
    workspace.write("long.md", &body);
    let runtime = workspace.runtime(&[]);
    let pages = walk(
        &runtime,
        "localFetch",
        json_fixture(r#"{"queries": [{"path": "long.md"}], "responseChars": 20000}"#),
    )
    .await;
    assert!(pages.len() > 1, "more than one page");
    // The first page says it reads on: its row fits the window (X3), so the
    // row's own walk continues it, or a response page when one is cut.
    assert!(
        pages[0]["next"].is_object()
            || pages[0]["results"][0]["data"]["pagination"]["hasMore"] == true,
        "{}",
        pages[0]
    );
    assert!(!the_next_calls(&pages[0]).is_empty(), "a way on");
    let read = pages
        .iter()
        .flat_map(|page| page["results"].as_array().into_iter().flatten())
        .filter_map(|row| row["data"]["content"].as_str())
        .flat_map(str::lines)
        .map(|line| {
            octocode_runtime_base::response::numbered::numbered_row(line)
                .expect("numbered")
                .text
        })
        .collect::<Vec<_>>();
    assert_eq!(read, body.lines().collect::<Vec<_>>());
    runtime.close().await;
}

#[tokio::test]
async fn a_batch_walks_every_row_on_one_handle_under_its_own_index() {
    let workspace = Workspace::new();
    workspace.write("a/one.txt", numbered(1, 30));
    workspace.write("b/two.txt", numbered(2, 12));
    workspace.write("c/three.txt", numbered(3, 50));
    let runtime = workspace.runtime(&[]);
    let row = |path: &str| json!({"rgCommand": format!("rg -i needle {path}")});
    let pages = walk(
        &runtime,
        "localSearch",
        json!({"queries":[row("a"),{"rgCommand":"rg -i needle a","bogus":true},row("b"),row("c")],"responseChars":1200}),
    )
    .await;
    assert!(pages.len() > 2, "several hops: {}", pages.len());
    let mut seen = BTreeSet::new();
    pages.iter().for_each(|page| collect_hits(page, &mut seen));
    let lines = |index: u64, file: &str| {
        seen.iter()
            .filter(|(at, path, _)| *at == index && path.ends_with(file))
            .count()
    };
    assert_eq!(lines(0, "one.txt"), 30, "row 0 whole");
    assert_eq!(lines(2, "two.txt"), 12, "row 2 keeps its index");
    assert_eq!(lines(3, "three.txt"), 50, "row 3 keeps its index");
    assert_eq!(seen.len(), 92, "no other hit");
    let rejected = pages
        .iter()
        .flat_map(|page| page["results"].as_array().into_iter().flatten())
        .filter(|row| row["status"] == "error")
        .count();
    assert_eq!(rejected, 1, "the rejected row shows once");
    runtime.close().await;
}

#[tokio::test]
async fn a_batch_that_fits_states_one_call_and_no_page_counters() {
    let workspace = Workspace::new();
    workspace.write("a/one.txt", numbered(1, 8));
    workspace.write("b/two.txt", numbered(2, 8));
    let runtime = workspace.runtime(&[]);
    let row = |path: &str| json!({"rgCommand": format!("rg -i needle {path}")});
    let first = runtime
        .run(
            "fits".into(),
            "localSearch".into(),
            json!({"queries":[row("a"),row("b")],"responseChars":900}),
        )
        .await
        .expect("batch")
        .structured_content;
    // One call continues both rows; no row carries a walk or a page
    // counter of its own.
    assert!(first["next"]["input"]["cursor"].is_string(), "{first}");
    let mut walks = Vec::new();
    row_walks(&first["results"], &mut walks);
    assert!(walks.is_empty(), "{first}");
    for row in first["results"].as_array().expect("rows") {
        assert!(
            row["data"].pointer("/pagination/hasMore").is_none(),
            "{row}"
        );
        assert!(row.get("rowPart").is_none(), "{row}");
    }
    runtime.close().await;
}

#[tokio::test]
async fn a_batch_where_one_row_has_more_keeps_that_rows_own_lead() {
    let workspace = Workspace::new();
    workspace.write("a/one.txt", numbered(1, 2));
    workspace.write("b/two.txt", numbered(2, 30));
    let runtime = workspace.runtime(&[]);
    let row = |path: &str| json!({"rgCommand": format!("rg -i needle {path}")});
    let first = runtime
        .run(
            "one-lead".into(),
            "localSearch".into(),
            json!({"queries":[row("a"),row("b")],"responseChars":900}),
        )
        .await
        .expect("batch")
        .structured_content;
    // The reply's next continues the one row that reads on.
    assert!(first["next"]["input"]["cursor"].is_string(), "{first}");
    let rest = runtime
        .run(
            "one-lead-2".into(),
            "localSearch".into(),
            first["next"]["input"].clone(),
        )
        .await
        .expect("the rest")
        .structured_content;
    let rows = rest["results"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "only the unfinished row continues: {rest}");
    assert_eq!(rows[0]["index"], 1, "{rest}");
    runtime.close().await;
}

#[tokio::test]
async fn one_handle_is_the_same_handle_on_both_reads_of_one_answer() {
    let workspace = Workspace::new();
    workspace.write("a/one.txt", numbered(1, 8));
    workspace.write("b/two.txt", numbered(2, 8));
    let runtime = workspace.runtime(&[]);
    let row = |path: &str| json!({"rgCommand": format!("rg -i needle {path}")});
    let input = json!({"queries":[row("a"),row("b")],"responseChars":900});
    let mut handles = Vec::new();
    for call in 0..2 {
        let output = runtime
            .run(format!("same-{call}"), "localSearch".into(), input.clone())
            .await
            .expect("batch")
            .structured_content;
        handles.push(output["next"]["input"].clone());
    }
    assert_eq!(handles[0], handles[1]);
    assert!(handles[0]["cursor"].is_string(), "one handle for both rows");
    runtime.close().await;
}

/// The pages of a batch's hop re-execute under the rows' original indices when
/// the saved response was evicted.
#[tokio::test]
async fn an_evicted_page_of_a_batch_hop_keeps_its_rows_indices() {
    let workspace = Workspace::new();
    workspace.write("a/one.txt", numbered(1, 30));
    workspace.write("b/two.txt", numbered(2, 30));
    let row = |path: &str| json!({"rgCommand": format!("rg -i needle {path}")});
    let pages_dir = workspace.home.join("tmp/response-pages");
    let mut queue = std::collections::VecDeque::from([
        json!({"queries":[{"rgCommand":"rg -i needle a","bogus":true},row("a"),row("b")],"responseChars":900}),
    ]);
    let mut seen = BTreeSet::new();
    let mut calls = 0;
    while let Some(input) = queue.pop_front() {
        calls += 1;
        assert!(calls < 200, "the walk terminates");
        let runtime = workspace.runtime(&persistent());
        let output = runtime
            .run(format!("evict-{calls}"), "localSearch".into(), input)
            .await
            .unwrap_or_else(|error| panic!("call {calls}: {error:?}"))
            .structured_content;
        runtime.close().await;
        collect_hits(&output, &mut seen);
        evict(&pages_dir);
        queue.extend(the_next_calls(&output));
    }
    let of = |index: u64| seen.iter().filter(|(at, _, _)| *at == index).count();
    assert_eq!(
        (of(1), of(2)),
        (30, 30),
        "both rows whole under their index"
    );
}

fn evict(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        std::fs::remove_file(entry.path()).expect("evict entry");
    }
}
