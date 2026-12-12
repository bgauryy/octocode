//! A walk-order content window ends at a start of its pages (TE3): it reads
//! the files its pages need, not its scope; its totals are floors
//! (`countScope: loaded`, no `matchCount`), never a coverage gap; every page
//! but the walk's last is whole, wherever a window ends; and the walk goes
//! on through `next.nextPage`, each match once.
use super::super::test_rows::{ast_chain, ast_rows, run, run_window};
use octocode_runtime_base::test_support::Fixture;
use serde_json::{Value, json};

/// `files` Rust files, each with `per_file` calls of `hit`.
fn hits(files: usize, per_file: usize) -> Fixture {
    let root = Fixture::new();
    for file in 0..files {
        let calls = (0..per_file)
            .map(|n| format!("    hit({n});\n"))
            .collect::<String>();
        root.write(&format!("f{file:02}.rs"), format!("fn f() {{\n{calls}}}\n"));
    }
    root
}

fn query(root: &Fixture, limit: Option<u64>) -> Value {
    let mut query =
        json!({"operation":"match","path":root.0,"parser":"rust","rule":{"pattern":"hit($A)"}});
    if let Some(limit) = limit {
        query["limit"] = json!(limit);
    }
    query
}

/// Page 1 of a broad rule reads through the file that fills it: the window
/// is that one file, ending where page 2 starts inside it, its count a floor
/// of what it lists, and nothing about it is partial.
#[test]
fn a_content_page_reads_only_the_files_its_page_needs() {
    let root = hits(40, 3);
    let out = run(&root.0, query(&root, Some(2))).expect("page 1");
    assert_eq!(out["files"].as_array().map(Vec::len), Some(1), "{out}");
    assert_eq!(
        out["pagination"]["total"], 2,
        "only f00 was read, up to page 2: {out}"
    );
    assert_eq!(out["pagination"]["countScope"], "loaded", "{out}");
    assert_eq!(out["pagination"]["hasMore"], true, "{out}");
    assert!(out.get("matchCount").is_none(), "no final count: {out}");
    for absent in ["partialReasons", "isPartial", "coverage"] {
        assert!(out.get(absent).is_none(), "{absent}: {out}");
    }
    assert!(
        !out.to_string().contains("structural.scan.truncated"),
        "a filled page is no time cut: {out}"
    );
    assert!(out["next"]["nextPage"].is_object(), "{out}");
    assert!(out["next"].get("expandScan").is_none(), "{out}");
}

/// Page 1 of a large scope reads only the files its page needs, never the
/// scope, and never a file again for a count: it states what it found so
/// far (`pagination.total`, `countScope: loaded`) and how many files it
/// read (`filesScanned`), and leads to the countMatches view of the same
/// rule, the one call that counts every match.
#[test]
fn page_one_of_a_large_scope_reads_only_the_files_its_page_needs() {
    let files = 800;
    let root = hits(files, 3);
    let watch = octocode_engine::text::read_watch::Watch::under(&root.0);
    // The automatic page window of a reply.
    let out = run_window(&root.0, query(&root, None), 8_000).expect("page 1");
    let read = watch.files();
    assert!(
        read * 4 < files,
        "{read} of {files} files read for page 1: {out}"
    );
    assert!(out.get("matchCount").is_none(), "no final count: {out}");
    assert_eq!(out["pagination"]["countScope"], "loaded", "{out}");
    let scanned = out["filesScanned"].as_u64().expect("files scanned so far");
    assert!(scanned > 0 && scanned * 4 < files as u64, "{out}");
    let count = octocode_runtime_base::test_support::checks::related_call(
        &out,
        "structureSearch",
        |input| input["queries"][0]["view"] == "countMatches",
    );
    let counted = run(&root.0, count["input"]["queries"][0].clone()).expect("count");
    assert_eq!(counted["matchCount"], files * 3, "{counted}");
    // The reply as served keeps both facts beside its evidence rows.
    let served = octocode_runtime_base::test_support::published(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &out,
    );
    let data = &served["results"][0]["data"];
    assert_eq!(data["filesScanned"], scanned, "{served}");
    assert!(
        data["related"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|call| call["input"]["queries"][0]["view"] == "countMatches"),
        "{served}"
    );
}

/// The window's last page leads on through `nextPage` to the next window,
/// and walking every page reads each match of the scope exactly once, as
/// the whole scan would list them.
#[test]
fn walking_paged_windows_reads_every_match_once() {
    for (files, per_file, limit) in [(40, 3, Some(2)), (25, 1, Some(4)), (12, 7, None)] {
        let root = hits(files, per_file);
        let pages = ast_chain(&root.0, query(&root, limit));
        let rows = ast_rows(&pages);
        let distinct = rows.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            rows.len(),
            files * per_file,
            "{files}x{per_file}: {pages:?}"
        );
        assert_eq!(distinct.len(), rows.len(), "each match once");
        // In walk order: file by file, each file's calls in source order.
        let order = rows
            .iter()
            .map(|row| row.split(' ').next().unwrap_or_default().to_owned())
            .collect::<Vec<_>>();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted, "walk order");
        // Every page starts where the rows read before it end, across
        // windows too, and its total is the scope's or a floor of it.
        let mut read = 0_u64;
        for page in &pages {
            let pagination = &page["pagination"];
            assert_eq!(pagination["offset"], read, "{page}");
            let shown = page["files"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|file| file["matches"].as_array().map_or(0, Vec::len))
                .sum::<usize>() as u64;
            read += shown;
            let total = pagination["total"].as_u64().expect("total");
            assert!(read <= total, "{page}");
            if pagination.get("countScope").is_none() {
                assert_eq!(total, (files * per_file) as u64, "{page}");
            }
        }
        let last = pages.last().expect("a last page");
        assert_eq!(last["pagination"]["hasMore"], false, "{last}");
        for page in &pages {
            assert!(page.get("partialReasons").is_none(), "{page}");
        }
    }
}

/// A scope its first page reads whole keeps its exact count: no window
/// was cut, so `matchCount` stands and pagination counts it all.
#[test]
fn a_scope_one_page_holds_keeps_its_exact_count() {
    let root = hits(3, 2);
    let out = run(&root.0, query(&root, None)).expect("page");
    assert_eq!(out["matchCount"], 6, "{out}");
    assert!(out["pagination"].get("countScope").is_none(), "{out}");
}

/// The window a page ends depends only on the files and the page, never on
/// how the scan's chunks were cut or how busy the process is: a page read
/// again under another response window of the same size names the same
/// files, and every continuation page agrees with the page before it.
#[test]
fn a_window_ends_at_the_same_file_on_every_run() {
    let root = hits(30, 2);
    let first = run_window(&root.0, query(&root, None), 400).expect("page 1");
    let again = run_window(&root.0, query(&root, None), 400).expect("page 1 again");
    assert_eq!(first["pagination"], again["pagination"]);
    assert_eq!(first["files"], again["files"]);
    assert_eq!(first["next"], again["next"]);
}

/// A later window reads at least as many candidates as the windows before
/// it, so a walk through the scope takes a number of windows logarithmic in
/// it, not one per page.
#[test]
fn later_windows_grow_so_a_walk_takes_few_windows() {
    let root = hits(64, 1);
    let pages = ast_chain(&root.0, query(&root, Some(1)));
    assert_eq!(ast_rows(&pages).len(), 64);
    let windows = pages
        .iter()
        .filter(|page| page["pagination"]["offset"] == 0)
        .count();
    assert!(
        windows <= 8,
        "{windows} windows for 64 files: each window at least doubles"
    );
}

/// Page 1 holds `limit` matches; every later page fills the window, however
/// the windows split the files, and the walk lists every match once.
#[test]
fn page_one_holds_limit_and_later_pages_fill_across_windows() {
    for (files, per_file, limit) in [(40, 3, 2), (12, 7, 3), (5, 40, 9), (64, 1, 5)] {
        let root = hits(files, per_file);
        let pages = ast_chain(&root.0, query(&root, Some(limit)));
        let shown = pages
            .iter()
            .map(|page| {
                page["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|file| file["matches"].as_array().map_or(0, Vec::len))
                    .sum::<usize>()
            })
            .collect::<Vec<_>>();
        let total = files * per_file;
        assert_eq!(shown.iter().sum::<usize>(), total, "{shown:?}");
        assert_eq!(
            shown[0], limit as usize,
            "{files}x{per_file} limit {limit}: {shown:?}"
        );
        assert!(
            pages.len() < total.div_ceil(limit as usize),
            "later pages fill the window: {shown:?}"
        );
    }
}

/// A window that ends inside a file pins it: the next window lists that
/// file's rest only while it is unchanged, and restarts the walk when it
/// changed, never listing its matches from two versions.
#[test]
fn a_file_a_window_ended_inside_stays_pinned_for_the_next_window() {
    let root = hits(3, 5);
    let first = run(&root.0, query(&root, Some(2))).expect("page 1");
    assert_eq!(first["pagination"]["countScope"], "loaded", "{first}");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert!(next.is_object(), "{first}");
    let second = run(&root.0, next.clone()).expect("page 2");
    assert!(second.get("errorCode").is_none(), "{second}");
    assert_eq!(second["pagination"]["offset"], 2, "{second}");
    let first_rows = ast_rows(std::slice::from_ref(&first));
    let second_rows = ast_rows(std::slice::from_ref(&second));
    assert!(
        second_rows.iter().all(|row| !first_rows.contains(row)),
        "no row twice: {first} {second}"
    );
    root.write("f00.rs", "fn f() {\n    hit(10);\n    hit(11);\n}\n");
    let moved = run(&root.0, next).expect("page 2 again");
    assert_eq!(moved["errorCode"], "staleSnapshot", "{moved}");
}

/// Every page within a window fills the response window as published (its
/// rows, the declarations they name, the census on page 1): one more row,
/// with its file's header when it opens a file, would not fit. Only the
/// page a window's end cuts, and the walk's last, may be short.
#[test]
fn budget_filled_pages_stay_full_across_windows_with_a_census() {
    let root = hits(60, 4);
    root.write("notes.toml", "key = 1\n");
    root.write("app.py", "def f():\n    pass\n");
    root.write(".hidden/skipped.rs", "fn g() { hit(0); }\n");
    let window = 3000;
    let budget = super::content_budget_of(&root.0, window, &query(&root, None));
    let published = |page: &Value| {
        let public = octocode_runtime_base::test_support::published(
            octocode_runtime_base::id::ToolId::StructureSearch,
            page,
        );
        let mut data = public["results"][0]["data"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        octocode_runtime_base::response::hoist::apply_on(
            octocode_runtime_base::id::ToolId::StructureSearch,
            &mut data,
        );
        data.get("files").cloned().unwrap_or(Value::Null)
    };
    let size = |value: &Value| octocode_engine::json_size::utf16_units(value).expect("size") + 1;
    // The most one more row adds: a file opened with its header, its
    // declaration and that row.
    let mut unit = 0;
    let mut in_window = Vec::new();
    let mut seen = Vec::new();
    let mut next = query(&root, None);
    loop {
        let page = run_window(&root.0, next, window).expect("page");
        seen.extend(ast_rows(std::slice::from_ref(&page)));
        let files = published(&page);
        for file in files.as_array().into_iter().flatten() {
            let mut opened = file.clone();
            opened["matches"] =
                Value::Array(file["matches"].as_array().expect("rows")[..1].to_vec());
            unit = unit.max(size(&opened));
        }
        let Some(call) = page["next"]["nextPage"]["input"]["queries"].get(0) else {
            break;
        };
        // A page the window's end cut short (the declarations its rows name
        // cost more than the scan priced) is followed by the next window's.
        if call.get("rowOffset").is_some() {
            in_window.push(size(&files) - 1);
        }
        next = call.clone();
    }
    assert!(in_window.len() >= 2, "{in_window:?}");
    let distinct = seen.iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(seen.len(), 60 * 4, "{in_window:?}");
    assert_eq!(distinct.len(), seen.len(), "each match once");
    for filled in &in_window {
        assert!(
            *filled <= budget && budget - filled < unit,
            "a page within a window is full: {filled} of {budget} chars, one more row adds up to {unit}: {in_window:?}"
        );
    }
}

/// A page follows the caller's size: a larger window lists more rows on
/// page 1, and a walk whose pages each read under another window (each
/// call's own `responseChars`) still lists every match exactly once, in
/// walk order, across scan windows.
#[test]
fn every_page_follows_its_own_window_and_the_walk_lists_each_match_once() {
    let root = hits(60, 4);
    let small = run_window(&root.0, query(&root, None), 3_000).expect("small page");
    let large = run_window(&root.0, query(&root, None), 60_000).expect("large page");
    let count = |page: &Value| ast_rows(std::slice::from_ref(page)).len();
    assert!(
        count(&large) > 2 * count(&small),
        "{} vs {}",
        count(&large),
        count(&small)
    );
    for sizes in [[3_000, 60_000, 8_000], [60_000, 2_500, 30_000]] {
        let mut seen = Vec::new();
        let mut next = query(&root, None);
        for call in 0.. {
            assert!(call < 400, "nonterminating walk");
            // A fresh process keeps no scan: each later page rescans the
            // window its cursor names.
            if let Some(snapshot) = next["snapshot"].as_str() {
                super::memo::SCANS.evict(snapshot);
            }
            let page = run_window(&root.0, next, sizes[call % sizes.len()]).expect("page");
            assert!(page.get("errorCode").is_none(), "{sizes:?}: {page}");
            seen.extend(ast_rows(std::slice::from_ref(&page)));
            let Some(call) = page["next"]["nextPage"]["input"]["queries"].get(0) else {
                break;
            };
            next = call.clone();
        }
        let distinct = seen.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!((seen.len(), distinct.len()), (240, 240), "{sizes:?}");
    }
}
