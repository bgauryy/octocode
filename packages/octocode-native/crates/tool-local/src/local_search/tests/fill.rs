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
    // Minified rows are shorter: the fixture pages more than twice at the
    // narrower window only.
    let cases: [(&str, bool, &[usize]); 3] = [
        ("traversal", false, &[6_000, 8_000]),
        ("path", false, &[6_000, 8_000]),
        ("traversal", true, &[6_000]),
    ];
    for (sort, minify, windows) in cases {
        for &window in windows {
            let budget = crate::local_search::executor::plain_entry_budget(window);
            let (walk, pages) = walk_search(
                root.path(),
                serde_json::json!({
                    "path": root.path(), "matchString": ["let "],
                    "sort": {"by": sort, "order": "asc"}, "minify": minify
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
                    "{sort} minify {minify} {window} page {}: {used} of {budget} chars leaves room for the next page's first row ({next})",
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
        .find(|window| crate::local_search::executor::plain_entry_budget(*window) >= needed)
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
    let budget = crate::local_search::executor::plain_entry_budget(window);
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

/// Chars `entry` (a next page's first published file entry) would add to
/// `page` as the page publishes it: its item alone inside a folder group the
/// page already opened, else the entry whole.
fn appended_chars(page: &serde_json::Value, entry: &serde_json::Value) -> usize {
    let Some((key, first)) = entry
        .as_object()
        .and_then(|group| group.iter().next())
        .and_then(|(key, items)| Some((key, items.as_array()?.first()?)))
    else {
        return entry_chars(entry);
    };
    let joins = published_files(page)
        .iter()
        .filter_map(serde_json::Value::as_object)
        .any(|group| group.contains_key(key));
    if joins {
        entry_chars(first)
    } else {
        entry_chars(&serde_json::json!({ key: [first] }))
    }
}

/// A list or count page is full as a content page is: its entries are
/// priced as the reply publishes them (`"name (n)"` strings in folder
/// groups), so the file that opens the next page would not have fit this
/// one.
#[test]
fn every_list_page_but_the_last_holds_all_its_budget_allows() {
    let root = tempfile::tempdir().expect("fixture");
    for dir in 0..20 {
        let folder = root.path().join(format!("pkg_{dir:02}/src/module"));
        fs::create_dir_all(&folder).expect("folder");
        for file in 0..60 {
            let body = "needle here\n".repeat(1 + (file % 7));
            fs::write(folder.join(format!("handler_{file:03}.ts")), body).expect("file");
        }
    }
    let mut short = Vec::new();
    for view in ["files", "countLines", "countMatches"] {
        for window in [3_000usize, 8_000] {
            let budget = crate::local_search::executor::plain_entry_budget(window);
            let (walk, pages) = walk_search(
                root.path(),
                serde_json::json!({"path": root.path(), "matchString": ["needle"], "view": view}),
                Some(window),
            );
            assert!(!walk.rows.is_empty());
            assert!(pages.len() > 2, "{view} {window}: the fixture pages");
            for (at, pair) in pages.windows(2).enumerate() {
                let used = items(&pair[0]);
                assert!(
                    used <= budget,
                    "{view} {window} page {}: {used} > {budget}",
                    at + 1
                );
                let opening = published_files(&pair[1]);
                let next = appended_chars(&pair[0], opening.first().expect("a next page's file"));
                if used + next <= budget {
                    short.push(format!(
                        "{view} {window} page {}: {used} of {budget} chars leaves room for the next page's first file ({next})",
                        at + 1
                    ));
                }
            }
        }
    }
    assert!(short.is_empty(), "{}", short.join("\n"));
}

/// A page whose row discloses a long `skippedPaths` (a credential file
/// withheld in each of many long-named directories) still fits its window
/// and fills it: the cut reserves the row its scan measured, each path as
/// the response names it, not a fixed share.
#[test]
fn a_page_beside_a_long_skipped_paths_list_fits_its_window() {
    let root = tempfile::tempdir().expect("fixture");
    for dir in 0..24 {
        let folder = root.path().join(format!(
            "service_{dir:02}_{}/config/testdata",
            "x".repeat(150)
        ));
        fs::create_dir_all(&folder).expect("folder");
        fs::write(folder.join("credentials.json"), "{}\n").expect("withheld");
        for file in 0..5 {
            fs::write(
                folder.join(format!("notes_{file}.txt")),
                "needle here\n".repeat(4),
            )
            .expect("file");
        }
    }
    let (policy, _) = crate::test_support::policy_for(root.path());
    let window = 8_000;
    let mut widest_skipped = 0;
    for view in ["content", "files", "countMatches"] {
        let asked =
            serde_json::json!({"path": root.path(), "matchString": ["needle"], "view": view});
        let (walk, pages) = walk_search(root.path(), asked.clone(), Some(window));
        assert!(!walk.rows.is_empty());
        // Each page as the response delivers it: repeated fields hoisted,
        // paths named as rows name them.
        let delivered = pages
            .iter()
            .map(|page| {
                let published =
                    octocode_runtime_base::test_support::published(ToolId::LocalSearch, page);
                let mut data = published["results"][0]["data"].clone();
                if let Some(fields) = data.as_object_mut() {
                    octocode_runtime_base::response::hoist::apply_on(ToolId::LocalSearch, fields);
                }
                octocode_runtime_base::response::paths::shown_paths(
                    false, &mut data, &policy, &asked,
                );
                data
            })
            .collect::<Vec<_>>();
        let entry_sizes = delivered
            .iter()
            .flat_map(|data| data["files"].as_array().cloned().unwrap_or_default())
            .map(|entry| entry_chars(&entry))
            .collect::<Vec<_>>();
        let widest_entry = entry_sizes.iter().copied().max().unwrap_or(0);
        for (at, data) in delivered.iter().enumerate() {
            let skipped = data.get("skippedPaths").map_or(0, |skipped| {
                ",\"skippedPaths\":".len() + utf16_units(skipped).expect("size")
            });
            widest_skipped = widest_skipped.max(skipped);
            let row = utf16_units(data).expect("size");
            assert!(
                row <= window,
                "{view} page {}: {row} chars > {window}",
                at + 1
            );
            // A page with a next one leaves no room for another entry.
            if at + 1 < delivered.len() {
                let rows = data["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(entry_chars)
                    .sum::<usize>();
                let budget = crate::local_search::executor::plain_entry_budget(window);
                assert!(
                    rows + skipped + widest_entry > budget,
                    "{view} page {}: {rows} chars of entries and {skipped} of skippedPaths leave room for a {widest_entry}-char entry in {budget}",
                    at + 1
                );
            }
        }
    }
    // More than a fixed row reserve would have left it.
    assert!(
        widest_skipped > octocode_runtime_base::response::page_windows::ROW_SKELETON_CHARS,
        "the fixture withholds many paths ({widest_skipped} chars)"
    );
}

/// A minified row is its hit line without indentation, and no row names a
/// declaration or key path; without `minify` the same search names them.
#[test]
fn a_minified_row_is_its_line_without_indentation_or_names() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("hot.rs"), let_heavy_rust("handler", 3)).expect("source");
    fs::write(
        root.path().join("app.json"),
        "{\n  \"server\": {\n    \"let \": 1\n  }\n}\n",
    )
    .expect("config");
    let files = |minify: bool| {
        let (_, pages) = walk_search(
            root.path(),
            serde_json::json!({"path": root.path(), "matchString": ["let "], "minify": minify}),
            Some(200_000),
        );
        assert_eq!(pages.len(), 1);
        published_files(&pages[0])
    };
    let named = files(false);
    assert!(named.iter().any(|file| file.get("declarations").is_some()));
    assert!(named.iter().any(|file| file.get("matchKeys").is_some()));
    let lean = files(true);
    assert_eq!(lean.len(), named.len(), "minify shows every hit file");
    for file in &lean {
        assert!(file.get("declarations").is_none(), "{file}");
        assert!(file.get("matchKeys").is_none(), "{file}");
        for row in file["matches"].as_array().expect("rows") {
            let text = row.as_str().expect("a hit string");
            let (_, value) = text.split_once(':').expect("line:text");
            assert!(!value.starts_with([' ', '\t']), "{text}");
            assert!(!text.contains(" (in "), "{text}");
        }
    }
}

/// A document's hits state the key path of their line, which is most of
/// what they take: a page is cut with it, so it holds its hits, every key
/// path of their lines and nothing past its budget, whatever the rows are.
/// Cut without it, a page outgrows its reply and its hits and key paths
/// arrive in different ones.
#[test]
fn pages_of_a_document_hold_their_hits_with_their_key_paths() {
    const PACKAGES: usize = 400;
    let root = tempfile::tempdir().expect("fixture");
    let package = |index: usize| format!("node_modules/@scope/a-package-with-a-name-{index:04}");
    let body = (0..PACKAGES)
        .map(|index| {
            format!(
                "    \"{}\": {{\n      \"version\": \"1.0.{index}\",\n      \"license\": \"MIT\"\n    }}{}\n",
                package(index),
                if index + 1 < PACKAGES { "," } else { "" }
            )
        })
        .collect::<String>();
    fs::write(
        root.path().join("lock.json"),
        format!("{{\n  \"packages\": {{\n{body}  }}\n}}\n"),
    )
    .expect("document");
    let window = 8_000;
    let budget = crate::local_search::executor::plain_entry_budget(window);
    for shape in [
        serde_json::json!({}),
        serde_json::json!({"contextLines": {"before": 3, "after": 3}}),
        serde_json::json!({"view": "matchOnly"}),
    ] {
        let mut query = serde_json::json!({"path": root.path(), "matchString": ["\"license\""]});
        for (key, value) in shape.as_object().expect("fields") {
            query[key] = value.clone();
        }
        let (walk, pages) = walk_search(root.path(), query, Some(window));
        assert_eq!(walk.rows.len(), PACKAGES, "{shape}: every hit once");
        assert!(pages.len() > 1, "{shape}: {} pages", pages.len());
        let mut keyed = 0usize;
        for (at, page) in pages.iter().enumerate() {
            let used = items(page);
            assert!(used <= budget, "{shape} page {}: {used} > {budget}", at + 1);
            for file in published_files(page) {
                let keys = file["matchKeys"].as_object().expect("key paths");
                assert!(
                    keys.values()
                        .all(|key| key.as_str().is_some_and(|key| key.ends_with(".license"))),
                    "{file}"
                );
                keyed += keys.len();
                let place = |name: &str| {
                    file.as_object()
                        .and_then(|fields| fields.keys().position(|key| key == name))
                        .expect("the field")
                };
                assert!(place("matches") < place("matchKeys"), "hits first: {file}");
            }
        }
        assert_eq!(keyed, PACKAGES, "{shape}: each key path once");
    }
}

/// Context windows of nearby hits share lines, and the reply shows each
/// line once (one numbered block per run of lines): a page cut charges a
/// hit only the lines its window adds, so every page but the last holds
/// all its budget allows. Charged its whole window, a hit amid dense hits
/// pays for lines its neighbours already show, and its page stops early.
#[test]
fn context_pages_fill_their_budget_when_windows_overlap() {
    let root = tempfile::tempdir().expect("fixture");
    // A hit on every other line: each -C 3 window overlaps its neighbours'.
    let body = (0..600)
        .map(|n| {
            if n % 2 == 0 {
                format!("    let needle_{n:04} = compute({n:04});\n")
            } else {
                format!("    other_call_{n:04}();\n")
            }
        })
        .collect::<String>();
    fs::write(
        root.path().join("dense.rs"),
        format!("fn main() {{\n{body}}}\n"),
    )
    .expect("source");
    let window = 8_000;
    let budget = crate::local_search::executor::plain_entry_budget(window);
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({
            "path": root.path(), "matchString": ["needle"],
            "contextLines": {"before": 3, "after": 3}
        }),
        Some(window),
    );
    assert!(!walk.rows.is_empty());
    assert!(pages.len() > 2, "the fixture pages: {}", pages.len());
    // One hit adds at most its own line and the lines after it up to the
    // next hit's: two numbered lines, with their gutters and separators.
    let widest_line = body.lines().map(str::len).max().unwrap_or(0);
    let unit = 2 * (widest_line + "10000:\\n".len()) + "\"\",".len();
    for (at, page) in pages[..pages.len() - 1].iter().enumerate() {
        let used = items(page);
        assert!(used <= budget, "page {}: {used} > {budget}", at + 1);
        assert!(
            used + unit > budget,
            "page {}: {used} of {budget} chars leaves room for another hit ({unit})",
            at + 1
        );
    }
}
