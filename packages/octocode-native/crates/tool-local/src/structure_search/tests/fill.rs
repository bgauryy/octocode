//! A page fills the row's window as the response publishes it: no page but
//! the last is short by more than the row after it, a listing its window
//! holds is one page, a wider window lists proportionally more rows, and
//! a walk at any window lists every row once.
use super::super::publish::published_chars;
use super::*;

/// The tree, every entry modified at one time: a page states a time its rows
/// share once, so a tree written across a second's boundary would end a page
/// at the first row of the next second.
fn tree(root: &Fixture) {
    for dir in ["alpha", "beta/deep", "gamma", "delta/one/two"] {
        for n in 0..40 {
            root.write(&format!("{dir}/file_{n}.rs"), "x\n".repeat(n + 1));
        }
    }
    root.write("top.md", "t\n");
    stamp(&root.0);
}

fn stamp(path: &std::path::Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("fixture dir") {
            stamp(&entry.expect("fixture entry").path());
        }
    }
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    std::fs::File::open(path)
        .and_then(|entry| entry.set_modified(modified))
        .expect("stamp the fixture");
}

fn queries(root: &Fixture) -> Vec<Value> {
    vec![
        json!({"operation":"tree","path":root.0,"maxDepth":4}),
        json!({"operation":"files","path":root.0,"view":"details"}),
        json!({"operation":"files","path":root.0,"sort":{"by":"bytes"}}),
    ]
}

/// The most a row can add to a page: its entry as a lone string named from
/// the listed path, or as a group member that opens its group.
fn widest_addition(dir: &str, entry: &str) -> usize {
    let units = |value: Value| octocode_engine::json_size::utf16_units(&value).unwrap_or(0);
    let lone = units(json!(format!("{dir}/{entry}"))) + 1;
    let opened =
        octocode_runtime_base::response::groups::header_chars(dir) + units(json!(entry)) + 1;
    lone.max(opened)
}

/// Every page of `query` at `window`, each with its published size.
fn sized_pages(root: &Fixture, query: &Value, window: usize) -> Vec<(Value, usize)> {
    let (paths, _) = simple_policy(&root.0);
    walk_pages_budget(&root.0, query.clone(), Some(window))
        .into_iter()
        .map(|page| {
            let asked = octocode_runtime_base::test_support::opened(
                octocode_runtime_base::id::ToolId::StructureSearch,
                query,
            );
            let size = published_chars(&page, &paths, &asked);
            (page, size)
        })
        .collect()
}

#[test]
fn every_page_but_the_last_fills_its_window_to_within_its_next_row() {
    let root = Fixture::new();
    tree(&root);
    for query in queries(&root) {
        let whole = paths(&run(&root.0, query.clone()).expect("whole"));
        for window in [700, 1_300, 2_000] {
            let pages = sized_pages(&root, &query, window);
            assert!(pages.len() > 1, "{window}: {query}");
            let read = pages
                .iter()
                .flat_map(|(page, _)| paths(page))
                .collect::<Vec<_>>();
            assert_eq!(read, whole, "{window}: each row once, in order");
            for (at, (page, size)) in pages.iter().enumerate() {
                assert!(*size <= window, "{window}: page {at} is {size}: {page}");
                let Some((next, _)) = pages.get(at + 1) else {
                    continue;
                };
                // The next row as the next page states it: its name and
                // fields (size, lines, time), under its group's dir.
                let first = &listed(next)[0];
                let path = first["path"].as_str().expect("path");
                let (dir, _) = path.rsplit_once('/').unwrap_or(("", path));
                let entry = match &next["files"][0] {
                    Value::String(entry) => entry.clone(),
                    group => group["files"][0].as_str().expect("entry text").to_owned(),
                };
                assert!(
                    window - size < widest_addition(dir, &entry) + 20,
                    "{window}: page {at} is {size}, short of {path}: {page}"
                );
            }
        }
    }
}

#[test]
fn a_listing_its_window_holds_is_one_page() {
    let root = Fixture::new();
    tree(&root);
    for query in queries(&root) {
        let wide = sized_pages(&root, &query, 1_000_000);
        assert_eq!(wide.len(), 1, "{query}");
        let exact = sized_pages(&root, &query, wide[0].1);
        assert_eq!(exact.len(), 1, "a window of exactly its size: {query}");
        assert_eq!(exact[0].1, wide[0].1);
    }
}

#[test]
fn a_wider_window_lists_proportionally_more_rows() {
    let root = Fixture::new();
    tree(&root);
    for query in queries(&root) {
        let rows = |window| listed(&sized_pages(&root, &query, window)[0].0).len();
        let (narrow, wide) = (rows(1_000), rows(2_000));
        assert!(narrow > 1, "{query}");
        assert!(wide + 1 >= 2 * narrow, "{narrow} then {wide}: {query}");
    }
}
