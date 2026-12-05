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
    // A hit string names its declarations in its tags: read it back.
    let row = first
        .as_str()
        .and_then(octocode_runtime_base::response::symbol_outline::hit_row)
        .unwrap_or_else(|| first.clone());
    let named = ["enclosing", "declaration"]
        .into_iter()
        .filter_map(|key| row.get(key)?.as_u64())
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

/// What the `pagination` of the file whose row opens `page` adds when a page
/// shows only that row: nothing for a file of one row.
fn opening_split_charge(page: &serde_json::Value) -> usize {
    let files = published_files(page);
    let Some(entry) = files.first() else {
        return 0;
    };
    let total = entry["pagination"]["total"]
        .as_u64()
        .map(|total| total as usize)
        .or_else(|| entry["matches"].as_array().map(Vec::len))
        .unwrap_or(1);
    if total > 1 {
        crate::local_search::layout::pagination_chars_of(total)
    } else {
        0
    }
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
/// ranked scan's page is cut from its row offset with its own files
/// outlined, so its later pages are held to this as its first is.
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
            for (at, pair) in pages.windows(2).enumerate() {
                let used = items(&pair[0]);
                assert!(
                    used <= budget,
                    "{sort} {window} page {}: {used} > {budget}",
                    at + 1
                );
                // The row that opens the next page, with the `pagination`
                // its entry would carry here when its file goes on past it
                // (the cut charges a split entry's widest pagination).
                let next = opening_row(&pair[1]) + opening_split_charge(&pair[1]);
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

/// A file of 300,000 lines and a line of a megabyte: page 1 holds the first
/// hit with its path and line (a file over the outline ceiling names no
/// enclosing declaration, and its row says so); a hit in the long line
/// is a window of it with its column; every page holds its budget, unless
/// one row alone outgrows it; and the walk reaches each hit once.
#[test]
fn huge_files_and_lines_page_within_budget_and_reach_every_hit_once() {
    let root = tempfile::tempdir().expect("fixture");
    let filler = "// filler line\n".repeat(300_000);
    fs::write(
        root.path().join("big.rs"),
        format!("fn first() {{\n    needle();\n}}\n{filler}fn last() {{\n    needle();\n}}\n"),
    )
    .expect("big file");
    let long = "x".repeat(512 * 1024);
    fs::write(
        root.path().join("long.txt"),
        format!("{long} needle {long}\n"),
    )
    .expect("long line");
    let window = 2_500;
    let budget = octocode_runtime_base::response::page_windows::page_budget(Some(window));
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path": root.path(), "matchString": ["needle"]}),
        Some(window),
    );
    assert_eq!(walk.rows.len(), 3, "each hit once: {:?}", walk.rows);
    let first = &crate::test_support::hit_objects(&published_files(&pages[0])[0]);
    assert_eq!(first["path"], "big.rs", "{first}");
    let row = &first["matches"][0];
    assert_eq!(row["line"], 2, "{first}");
    // A file over the outline ceiling names no declaration: the row says so.
    assert!(row.get("enclosing").is_none(), "{first}");
    assert!(
        pages[0]["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|warning| warning
                .as_str()
                .is_some_and(|text| text.contains("over 1 MiB"))),
        "{}",
        pages[0]
    );
    for page in &pages {
        let files = published_files(page);
        let rows = files
            .iter()
            .map(|file| file["matches"].as_array().map_or(1, Vec::len))
            .sum::<usize>();
        let used = items(page);
        assert!(
            used <= budget || rows == 1,
            "{used} > {budget} over {rows} rows"
        );
        for file in files.iter().filter(|file| file["path"] == "long.txt") {
            let file = crate::test_support::hit_objects(file);
            let hit = &file["matches"][0];
            assert!(hit["column"].as_u64().is_some(), "{file}");
            assert!(
                hit["value"].as_str().expect("window").len() < long.len(),
                "a window of the line, not the line: {} chars",
                hit["value"].as_str().map_or(0, str::len)
            );
        }
    }
}
