//! `limit` is the rows page 1 lists: matches in view content, files in the
//! file views, top-level declarations in symbols. Page 1 ends at `limit`
//! rows or at the response window, whichever comes first; a later page
//! fills the window. Omitted, the window alone cuts pages, and a walk
//! reaches every row exactly once.
use super::paging_tests::{match_rows, numbered_functions, symbol_rows, walk};
use octocode_runtime_base::test_support::Fixture;
use serde_json::{Value, json};

fn file_rows(out: &Value) -> Vec<String> {
    out["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| file["path"].to_string())
        .collect()
}

fn fixture() -> Fixture {
    let root = Fixture::new();
    for file in 0..6 {
        let body = (0..=file)
            .map(|index| format!("hit({index});\n"))
            .collect::<String>();
        root.write(&format!("f{file}.ts"), body);
    }
    root.write("outline.ts", numbered_functions(9));
    root
}

fn matches(root: &Fixture, view: &str, limit: Option<u64>) -> Value {
    let mut row = json!({"operation":"match","rule":{"pattern":"hit($A)"},"path":root.0,"parser":"typescript","view":view});
    if let Some(limit) = limit {
        row["limit"] = json!(limit);
    }
    row
}

/// Walks `row` at each limit: page 1 holds 1..=limit rows, each later page
/// as many as the window holds (every page of the walk without a limit),
/// and the walk reaches the unlimited walk's rows once each.
fn check(
    root: &Fixture,
    row: impl Fn(Option<u64>) -> Value,
    rows: fn(&Value) -> Vec<String>,
    total: usize,
) {
    let all = walk(&root.0, row(None), rows);
    assert_eq!(all.len(), 1, "omitted limit: one window-cut page");
    assert_eq!(rows(&all[0]).len(), total);
    for limit in [1, 2, 5] {
        let pages = walk(&root.0, row(Some(limit)), rows);
        let counts = pages.iter().map(|out| rows(out).len()).collect::<Vec<_>>();
        assert!(
            (1..=limit as usize).contains(&counts[0]),
            "limit {limit}: {counts:?}"
        );
        // The window holds every row: what page 1 left is one page.
        assert!(
            pages.len() <= 2,
            "limit {limit} sizes page 1 only: {counts:?}"
        );
        let mut walked = pages.iter().flat_map(rows).collect::<Vec<_>>();
        walked.sort();
        let mut expected = rows(&all[0]);
        expected.sort();
        assert_eq!(walked, expected, "limit {limit}: every row once");
    }
}

#[test]
fn match_content_pages_hold_at_most_limit_matches() {
    let root = fixture();
    check(
        &root,
        |limit| matches(&root, "content", limit),
        match_rows,
        21,
    );
}

#[test]
fn match_file_pages_hold_at_most_limit_files() {
    let root = fixture();
    check(&root, |limit| matches(&root, "files", limit), file_rows, 6);
}

#[test]
fn symbol_pages_hold_at_most_limit_declarations() {
    let root = fixture();
    let row = |limit: Option<u64>| {
        let mut row = json!({"operation":"symbols","path":root.0.join("outline.ts")});
        if let Some(limit) = limit {
            row["limit"] = json!(limit);
        }
        row
    };
    check(&root, row, symbol_rows, 9);
}
