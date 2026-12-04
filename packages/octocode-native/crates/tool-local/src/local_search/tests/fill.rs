//! Pages fill their budget in the units the reply is published in: no page
//! but the last leaves room for the row that opens the next, and a result
//! whose published rows fit the budget is one reply.
use super::*;
use octocode_engine::json_size::utf16_units;
use octocode_runtime_base::id::ToolId;

/// A published page's `files` as the response states them.
fn published_files(page: &serde_json::Value) -> Vec<serde_json::Value> {
    let public = octocode_runtime_base::test_support::published(ToolId::LocalSearch, page);
    let mut data = public["results"][0]["data"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    octocode_runtime_base::response::hoist::apply_on(ToolId::LocalSearch, &mut data);
    data.get("files")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Chars `entry` takes in its page as the budget counts it: with its comma.
fn entry_chars(entry: &serde_json::Value) -> usize {
    utf16_units(entry).expect("size") + 1
}

/// Chars a published page's file entries take, as its budget counts them.
fn items(page: &serde_json::Value) -> usize {
    published_files(page).iter().map(entry_chars).sum()
}

/// Chars the first row of `page` takes as a page's first entry: its file
/// entry holding only that row and the declarations it names.
fn opening_row(page: &serde_json::Value) -> usize {
    let files = published_files(page);
    let mut entry = files.first().expect("a page with rows").clone();
    let Some(first) = entry["matches"]
        .as_array()
        .and_then(|rows| rows.first())
        .cloned()
    else {
        return entry_chars(&entry);
    };
    let named = ["enclosing", "declaration"]
        .into_iter()
        .filter_map(|key| first.get(key)?.as_u64())
        .collect::<std::collections::BTreeSet<_>>();
    let object = entry.as_object_mut().expect("entry");
    object.remove("pagination");
    object.insert("matches".into(), serde_json::json!([first]));
    if let Some(declarations) = object.get_mut("declarations") {
        let kept = declarations
            .as_array()
            .expect("declarations")
            .iter()
            .zip(0u64..)
            .filter(|(_, index)| named.contains(index))
            .map(|(declaration, _)| declaration.clone())
            .collect::<Vec<_>>();
        *declarations = serde_json::Value::Array(kept);
    }
    entry_chars(&entry)
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("fixture");
    for file in 0..4 {
        fs::write(
            root.path().join(format!("hot_{file}.rs")),
            let_heavy_rust(&format!("handler_{file}"), 12),
        )
        .expect("source");
    }
    fs::write(root.path().join("notes.txt"), "let it be\n".repeat(40)).expect("text");
    root
}

/// Every page but the last is full: the row that opens the next page would
/// not have fit it. Rows that share a declaration name it once per file
/// entry, so a page charged each row its declaration whole stops early. A
/// sorted cut outlines the files of its first page (and the row after it)
/// only: its later pages reserve names for the files no page outlined yet,
/// so only its first page is held to this.
#[test]
fn every_page_but_the_last_holds_all_its_budget_allows() {
    let root = fixture();
    for sort in ["traversal", "path"] {
        for window in [6_000usize, 9_000] {
            let budget = octocode_runtime_base::response::page_windows::page_budget(Some(window));
            let (walk, pages) = walk_search(
                root.path(),
                serde_json::json!({
                    "path": root.path(), "matchString": ["let "],
                    "sort": {"by": sort, "order": "asc"}
                }),
                Some(window),
            );
            assert!(!walk.rows.is_empty());
            assert!(pages.len() > 2, "{sort} {window}: the fixture pages");
            let held = if sort == "traversal" {
                pages.len() - 1
            } else {
                1
            };
            for (at, pair) in pages.windows(2).enumerate().take(held) {
                let used = items(&pair[0]);
                assert!(
                    used <= budget,
                    "{sort} {window} page {}: {used} > {budget}",
                    at + 1
                );
                let next = opening_row(&pair[1]);
                assert!(
                    used + next > budget,
                    "{sort} {window} page {}: {used} of {budget} chars leaves room for the next page's first row ({next})",
                    at + 1
                );
            }
        }
    }
}

/// A result whose published rows fit the budget is one reply, however many
/// of its rows share a declaration.
#[test]
fn a_result_whose_published_rows_fit_the_budget_is_one_reply() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("hot.rs"), let_heavy_rust("handler", 8)).expect("source");
    let start = serde_json::json!({"path": root.path(), "matchString": ["let "]});
    let (_, whole) = walk_search(root.path(), start.clone(), Some(200_000));
    assert_eq!(whole.len(), 1, "a wide window holds the result");
    let needed = items(&whole[0]);
    // The narrowest window whose budget holds every published row.
    let window = (needed..)
        .find(|window| {
            octocode_runtime_base::response::page_windows::page_budget(Some(*window)) >= needed
        })
        .expect("a window");
    let (walk, pages) = walk_search(root.path(), start, Some(window));
    assert!(!walk.rows.is_empty());
    assert_eq!(
        pages.len(),
        1,
        "{needed} published chars fit a {window}-char window's budget: {pages:?}"
    );
}
