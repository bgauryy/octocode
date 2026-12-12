use super::*;
use octocode_test_support::json_fixture;

#[test]
fn every_view_delivers_each_matching_file_or_line_once_at_multiple_budgets() {
    let root = tempfile::tempdir().expect("fixture");
    for file in 0..400 {
        fs::write(
            root.path().join(format!("f{file:03}.txt")),
            "alpha needle\nbeta needle needle\nother\n",
        )
        .expect("file");
    }
    for view in [
        "content",
        "files",
        "filesWithout",
        "countLines",
        "countMatches",
        "matchOnly",
    ] {
        for budget in [1500, 4500] {
            let term = if view == "filesWithout" {
                "missing"
            } else {
                "needle"
            };
            let (walk, pages) = walk_search(
                root.path(),
                serde_json::json!({
                    "path":root.path(),"matchString":[term],"view":view,"sort":{"by":"path","order":"asc"}
                }),
                Some(budget),
            );
            let count = if view == "matchOnly" {
                1200
            } else if view == "content" {
                800
            } else {
                400
            };
            assert_eq!(walk.rows.len(), count, "{view} budget {budget}");
            assert!(pages.len() > 1, "fixture must exercise continuation");
            for page in &pages {
                for file in page["files"].as_array().expect("files") {
                    if view == "countLines" {
                        assert_eq!(file["matchedLineCount"], 2, "{file}");
                    }
                    if view == "countMatches" {
                        assert_eq!(file["matchCount"], 3, "{file}");
                    }
                }
            }
        }
    }
}

/// L3: a list page fills its budget whatever order lists it. The traversal
/// walk and the path sort list the same name-sorted files, so their first
/// pages hold the same files: a traversal page priced on paths longer than
/// the ones it shows (the scan's, from the filesystem root) would stop
/// early, the more so the deeper the searched directory.
#[test]
fn a_traversal_list_page_fills_its_budget_as_a_sorted_one_does() {
    let root = tempfile::tempdir().expect("fixture");
    let scope = root.path().join("a/deeply/nested/search/scope");
    fs::create_dir_all(&scope).expect("scope");
    for file in 0..600 {
        fs::write(scope.join(format!("f{file:03}.txt")), "needle\n").expect("file");
    }
    for view in ["files", "countLines", "countMatches"] {
        for budget in [1_500, 4_500] {
            let first_page = |sort: &str| {
                let (_, pages) = walk_search(
                    root.path(),
                    serde_json::json!({
                        "path":scope,"matchString":["needle"],"view":view,
                        "sort":{"by":sort,"order":"asc"}
                    }),
                    Some(budget),
                );
                assert!(pages.len() > 1, "{view} {sort}: the fixture pages");
                pages[0]["files"].as_array().expect("files").len()
            };
            assert_eq!(
                first_page("traversal"),
                first_page("path"),
                "{view} budget {budget}"
            );
        }
    }
}

/// One file's spans span many pages, with no count per file bounding them:
/// walking its matchOnly pages reaches every span exactly once, across
/// every page edge inside the file.
#[test]
fn a_match_only_walk_reaches_every_span_of_a_file_across_its_pages() {
    let root = tempfile::tempdir().expect("fixture");
    let spans = 5_000;
    fs::write(root.path().join("many.txt"), "n\n".repeat(spans)).expect("file");
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["n"],"view":"matchOnly"}),
        Some(20_000),
    );
    assert!(pages.len() > 2, "the file's spans must cross page edges");
    let mut lines = walk
        .rows
        .iter()
        .map(|row| {
            row.split(':')
                .nth(1)
                .expect("line")
                .parse::<usize>()
                .expect("number")
        })
        .collect::<Vec<_>>();
    lines.sort_unstable();
    assert_eq!(lines, (1..=spans).collect::<Vec<_>>(), "each span once");
}

/// A scan whose matches pass what it may hold is refused, never shown in
/// part, with executable calls that answer within the bound: the per-file
/// counts of the same search, and a listing of the scope to split it by.
#[test]
fn a_scan_past_its_held_bound_is_refused_with_leads_that_answer() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("many.txt"), "n\n".repeat(2_000)).expect("file");
    let (policy, security) = policy_for(root.path());
    let bounded = crate::local_search::executor::test_held_limit(Some(16 * 1024));
    for view in ["content", "matchOnly"] {
        let q = ls_query(
            serde_json::json!({"path":root.path(),"matchString":["n"],"view":view}),
            None,
        );
        let error = search_in(&q, &policy, &security, None).expect_err("past the bound");
        assert_eq!(
            error.code,
            octocode_contract_types::ErrorCode::ScopeTooBroad,
            "{view}: {}",
            error.message
        );
        let calls = error.calls.expect("leads");
        let count = &calls["viewFileCount"];
        assert_eq!(
            count["input"]["queries"][0]["view"], "countMatches",
            "{calls}"
        );
        assert_eq!(calls["listScope"]["tool"], "structureSearch", "{calls}");
        assert!(calls.get("readFile").is_none(), "{calls}");
        let counted = ls_query(count["input"]["queries"][0].clone(), None);
        let counted = search_in(&counted, &policy, &security, None).expect("a count fits");
        assert_eq!(counted.stats.total_occurrences, Some(2_000), "{view}");
        let listing: octocode_tools_shared::structure_rows::ListingRow =
            serde_json::from_value(calls["listScope"]["input"]["queries"][0].clone())
                .expect("a structureSearch row");
        let listed = crate::structure_search::execute_structure(
            &listing,
            &policy,
            &security,
            &octocode_runtime_base::execution::cancel::NeverCancel,
            None,
        )
        .expect("the listing runs");
        assert!(listed.to_string().contains("many.txt"), "{view}: {listed}");
    }
    drop(bounded);
}

/// A walk of spans on one line judges that line once, however many pages
/// and spans it has: the page that first shows it keeps its judgment under
/// the digest of the bytes read, and every later page of the stored scan
/// cuts its spans from that (see `JudgedWindows`). So a page's scanning does
/// not grow with the line or the scan. Every span is delivered once.
#[test]
fn a_walk_of_spans_on_one_line_judges_the_line_once() {
    for spans in [6_000usize, 24_000] {
        let root = tempfile::tempdir().expect("fixture");
        fs::write(
            root.path().join("one.txt"),
            format!("{}\n", "a".repeat(spans)),
        )
        .expect("file");
        settle();
        let before = crate::local_search::verify::judged_on_this_thread();
        let (walk, pages) = walk_search(
            root.path(),
            serde_json::json!({"path":root.path(),"matchString":["a"],"view":"matchOnly"}),
            None,
        );
        let judged = crate::local_search::verify::judged_on_this_thread() - before;
        assert!(pages.len() > 1, "{spans}: one page");
        assert_eq!(walk.rows.len(), spans, "{spans}: each span once");
        assert!(pages.len() > 2, "{spans}: {} pages", pages.len());
        assert_eq!(judged, spans, "{spans}: {} pages", pages.len());
    }
}

/// A walk of 2,000 hits judges each file whole once, however many of its
/// hits a page shows and however many pages they span: the page that first
/// shows a file keeps its judgment for the rest of the walk. So whole-source
/// judgment costs one scan per shown file, never one per hit or per page.
/// Every hit is delivered once, with its line.
///
/// The pass of a text is kept by its digest beyond the walk
/// (`tools::judged_rows`): a matchOnly page and a second walk of the same
/// files, each a fresh search, scan nothing, and a file whose text changed
/// is scanned again, alone.
#[test]
fn a_walk_of_many_hits_judges_each_file_once() {
    let root = tempfile::tempdir().expect("fixture");
    let (files, hits) = (40usize, 50usize);
    let mut bytes = 0;
    let body_of = |file: usize| {
        (0..hits)
            .map(|hit| format!("const v{hit} = needle({file}, {hit});\n// plain line {hit}\n"))
            .collect::<String>()
    };
    for file in 0..files {
        let body = body_of(file);
        bytes += body.len();
        fs::write(root.path().join(format!("f{file:02}.ts")), body).expect("file");
    }
    settle();
    let asked = crate::local_search::verify::judged_on_this_thread;
    let scanned = octocode_runtime_base::security::scanned_on_this_thread;
    let (before, scanned_before) = (asked(), scanned());
    // A whole-scope order stores its scan: each file is judged once a walk
    // (a stream searches a split file again on the page that continues it).
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"],"sort":{"by":"path","order":"asc"}}),
        None,
    );
    assert_eq!(walk.rows.len(), files * hits, "each hit once");
    assert!(pages.len() > 1, "one page");
    // Each file's text once: its bytes, less its last line break.
    let once = bytes - files;
    assert_eq!(asked() - before, once, "each file judged once a walk");
    // The search's workers scan each text as they match it; the page's own
    // judgment takes that pass (kept by its digest) and scans nothing more.
    assert!(scanned() - scanned_before <= once, "each file scanned once");

    // Fresh searches of the same texts: a page of spans, and the walk again.
    let scanned_before = scanned();
    let (spans, _) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"],"view":"matchOnly"}),
        None,
    );
    assert_eq!(spans.rows.len(), files * hits, "each span once");
    let (again, _) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"]}),
        None,
    );
    assert_eq!(again.rows, walk.rows, "the same walk");
    assert_eq!(scanned() - scanned_before, 0, "kept passes scan nothing");

    // Another text of one file is another digest: it alone is scanned.
    let changed = format!("{}const last = needle(0, 0);\n", body_of(0));
    fs::write(root.path().join("f00.ts"), &changed).expect("file");
    settle();
    let scanned_before = scanned();
    let (after, _) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"]}),
        None,
    );
    assert_eq!(after.rows.len(), files * hits + 1, "the new hit too");
    assert!(scanned() - scanned_before < changed.len(), "one file");
}

/// A continuation of a stored scan prices about the rows it shows, not
/// every row of the scan: it cuts its own page from its row offset. The
/// bound holds alike for a small and a four times larger scan.
#[test]
fn a_continuation_prices_its_page_not_the_scan() {
    for spans in [12_000usize, 48_000] {
        let root = tempfile::tempdir().expect("fixture");
        fs::write(
            root.path().join("one.txt"),
            format!("{}\n", "a".repeat(spans)),
        )
        .expect("file");
        settle();
        let (policy, security) = policy_for(root.path());
        let q = ls_query(
            serde_json::json!({"path":root.path(),"matchString":["a"],"view":"matchOnly","sort":{"by":"path","order":"asc"}}),
            None,
        );
        let first = search_in(&q, &policy, &security, None).expect("page 1");
        let mut next = crate::test_support::next_page(&first);
        for page in 2..=4u32 {
            let before = crate::local_search::layout::priced_on_this_thread();
            let shown = search_in(
                next.as_ref().expect("a next page"),
                &policy,
                &security,
                None,
            )
            .expect("page");
            next = crate::test_support::next_page(&shown);
            let priced = crate::local_search::layout::priced_on_this_thread() - before;
            let shown = serde_json::to_value(&shown).expect("page");
            let rows = shown["files"]
                .as_array()
                .expect("files")
                .iter()
                .map(|file| file["matches"].as_array().map_or(0, Vec::len))
                .sum::<usize>();
            assert!(rows > 0, "{spans}: page {page} empty");
            // The rows it reads to see its page is full, the cut's pass
            // over them, and the file's rows its pagination looks ahead to:
            // each the page's own, the one past it, and those whose room
            // the file's `pagination` takes.
            let displaced = crate::local_search::layout::pagination_chars_of(spans)
                .div_ceil("\"1: (col 1)\",".len());
            assert!(
                priced <= 3 * (rows + 1 + displaced),
                "{spans}: page {page} priced {priced} for {rows} rows"
            );
        }
    }
}

/// A stored scan of many files, cut in small content pages, walks every hit
/// once: pages taken from the scan's kept cut join with no gap or repeat.
#[test]
fn a_stored_many_file_content_walk_shows_each_hit_once() {
    let root = tempfile::tempdir().expect("fixture");
    for file in 0..12 {
        let body = (0..20)
            .map(|line| format!("let needle_{file}_{line} = \"λ{line}\";\n"))
            .collect::<String>();
        fs::write(root.path().join(format!("f{file:02}.rs")), body).expect("file");
    }
    settle();
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"]}),
        Some(2500),
    );
    assert!(pages.len() > 3, "{} pages", pages.len());
    let mut seen = std::collections::BTreeSet::new();
    for page in &pages {
        for file in page["files"].as_array().expect("files") {
            for row in file["matches"].as_array().expect("matches") {
                let key = (
                    file["path"].as_str().expect("path").to_owned(),
                    row["line"].as_u64().expect("line"),
                );
                assert!(seen.insert(key.clone()), "{key:?} twice");
            }
        }
    }
    assert_eq!(seen.len(), 12 * 20);
    assert_eq!(walk.rows.len(), 12 * 20);
}

/// A walk of spans over a line with secrets, on the first page and on later
/// pages whose windows the stored scan already judged, runs over the line a
/// read serves: spans over a placeholder show no byte of the secret, spans
/// clear of it show their own bytes. Every span once.
#[test]
fn spans_across_a_secret_edge_stay_masked_on_every_page() {
    let token = "ghp_00ABCDEFGHIJKLMNOPQRSTUVWXYZ01234567";
    let line = format!("aaa {token} {} {token} aaaa", "a".repeat(20_000));
    let served = octocode_runtime_base::security::ContentSecurity::new()
        .sanitize_text(&line, Some(std::path::Path::new("one.txt")))
        .content
        .into_owned();
    assert!(!served.contains(token), "{served:.200}");
    let placeholders = served
        .match_indices("[REDACTED")
        .map(|(at, _)| at..at + served[at..].find(']').expect("closed") + 1)
        .collect::<Vec<_>>();
    assert_eq!(placeholders.len(), 2);
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("one.txt"), format!("{line}\n")).expect("file");
    settle();
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":[".{5}"],"regexEngine":"rust","view":"matchOnly"}),
        Some(2500),
    );
    assert_eq!(walk.rows.len(), served.len() / 5);
    let mut masked_on = std::collections::BTreeSet::new();
    for (index, page) in pages.iter().enumerate() {
        for row in page["files"][0]["matches"].as_array().expect("matches") {
            let at = row["column"].as_u64().expect("column") as usize - 1;
            let value = row["value"].as_str().expect("value");
            assert!(
                !value.contains("ghp_") && !value.contains("ABCDE"),
                "page {index}: {value}"
            );
            if placeholders
                .iter()
                .any(|shown| shown.start < at + 5 && at < shown.end)
            {
                masked_on.insert(index);
            } else {
                assert_eq!(value, &served[at..at + 5], "page {index}");
            }
        }
    }
    assert!(masked_on.contains(&0), "{masked_on:?}");
    assert!(masked_on.iter().any(|&page| page > 1), "{masked_on:?}");
}

/// A stored file rewritten between pages, with its size and time kept, is
/// refused by the next page's digest check: what an earlier page judged of
/// its old bytes never settles the new ones, and the new secret is not shown.
#[test]
fn a_file_rewritten_between_pages_reuses_no_earlier_judgment() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("one.txt");
    let line = "a".repeat(3_000);
    fs::write(&path, format!("{line}\n")).expect("file");
    settle();
    let (policy, security) = policy_for(root.path());
    let q = ls_query(
        serde_json::json!({"path":root.path(),"matchString":["a"],"view":"matchOnly"}),
        None,
    );
    let first = search_in(&q, &policy, &security, Some(6_000)).expect("page 1");
    let second = crate::test_support::next_page(&first).expect("page 2");
    let second = search_in(&second, &policy, &security, Some(6_000)).expect("page 2");
    let third = crate::test_support::next_page(&second).expect("page 3");
    let token = " ghp_00ABCDEFGHIJKLMNOPQRSTUVWXYZ01234567 ";
    let rewritten = format!(
        "{}{token}{}\n",
        &line[..1_000],
        &line[1_000 + token.len()..]
    );
    rewrite_keeping_stamp(&path, &rewritten);
    let error = search_in(&third, &policy, &security, Some(6_000)).expect_err("changed bytes");
    assert_eq!(
        error.code,
        octocode_contract_types::ErrorCode::StaleSnapshot,
        "{error:?}"
    );
    assert!(!format!("{error:?}").contains("ghp_"), "{error:?}");
}

/// A one-file scope past the held bound is refused with a read of that file,
/// which localFetch pages whole; the count and listing leads, which would
/// only name the same file again, are not offered.
#[test]
fn a_one_file_scan_past_its_held_bound_leads_to_a_read_of_that_file() {
    let root = tempfile::tempdir().expect("fixture");
    let file = root.path().join("many.txt");
    fs::write(&file, "n\n".repeat(2_000)).expect("file");
    let (policy, security) = policy_for(root.path());
    let bounded = crate::local_search::executor::test_held_limit(Some(16 * 1024));
    for view in ["content", "matchOnly"] {
        let q = ls_query(
            serde_json::json!({"path":file,"matchString":["n"],"view":view}),
            None,
        );
        let error = search_in(&q, &policy, &security, None).expect_err("past the bound");
        assert_eq!(
            error.code,
            octocode_contract_types::ErrorCode::ScopeTooBroad,
            "{view}: {}",
            error.message
        );
        assert!(
            error
                .hints
                .iter()
                .any(|hint| hint.contains("related[] localFetch call")),
            "{view}: {:?}",
            error.hints
        );
        let calls = error.calls.expect("leads");
        assert!(calls.get("viewFileCount").is_none(), "{calls}");
        assert!(calls.get("listScope").is_none(), "{calls}");
        let read = &calls["readFile"];
        assert_eq!(read["tool"], "localFetch", "{calls}");
        let read: octocode_contract_types::LocalFetchQuery =
            serde_json::from_value(read["input"]["queries"][0].clone()).expect("a localFetch row");
        let page = crate::local_fetch::execute_local_fetch(
            &read,
            &policy,
            &security,
            &octocode_runtime_base::execution::cancel::NeverCancel,
            None,
            false,
        );
        assert_eq!(page.error_code, None, "{view}: {page:?}");
        let content = page.content.as_deref().expect("page 1");
        assert!(content.starts_with("n\nn\n"), "{view}: {content:?}");
    }
    drop(bounded);
}

/// A file whose rows continue on later pages reports how many rows it has
/// in all, never a preview of their line numbers: the cursor reaches them.
#[test]
fn a_continuing_file_reports_its_total_without_a_line_preview() {
    let root = tempfile::tempdir().expect("fixture");
    let rows = 90_usize;
    fs::write(
        root.path().join("a.txt"),
        (1..=rows)
            .map(|line| format!("needle {line}\n"))
            .collect::<String>(),
    )
    .expect("source");
    let (_, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["needle"]}),
        Some(1500),
    );
    assert!(pages.len() > 1, "fixture must continue");
    for page in &pages[..pages.len() - 1] {
        let pagination = &page["files"][0]["pagination"];
        assert_eq!(pagination["hasMore"], true, "{pagination}");
        assert_eq!(pagination["total"], rows, "{pagination}");
        for key in ["moreLines", "moreLinesUnlisted"] {
            assert!(pagination.get(key).is_none(), "{key} in {pagination}");
        }
    }
}

/// A searched file's `declarations` arrive before the hits naming them on
/// every response page cut, at any `responseChars`: a hit's `enclosing`,
/// or the `declaration` of a hit that declares one, indexes a declaration
/// delivered on its part or an earlier one, and every declaration and hit
/// arrives once. Splitting the declarations once sent every hit first and
/// the declarations after them.
#[test]
fn response_pages_deliver_a_files_declarations_before_its_hits() {
    let source = (0..9)
        .map(|n| format!("fn a_test_whose_name_says_what_it_checks_{n}() {{\n    needle();\n}}\n"))
        .collect::<String>()
        + "fn needle() {}\n";
    // Files come in walk order: the file with the declarations first, then
    // the one that names none of its own: it lists no `declarations` key.
    let body = search_fixture(
        &[
            ("src/checks.rs", source.as_str()),
            ("src/needle.txt", "needle\n"),
        ],
        ls_query(
            json_fixture(r#"{"matchString": ["needle"], "wholeWord": true}"#),
            None,
        ),
    );
    assert_eq!(body["files"][0]["path"], "src/checks.rs", "{body}");
    assert!(body["files"][1].get("declarations").is_none(), "{body}");
    let file = &body["files"][0];
    assert_eq!(
        file["declarations"].as_array().map(Vec::len),
        Some(10),
        "{body}"
    );
    let declaring = file["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|hit| hit.get("declaration").is_some())
        .count();
    assert_eq!(declaring, 1, "{body}");
    // The response stage states every file's keys in one list order first.
    let mut structured = serde_json::json!({"results":[{"index":0,"data":body}]});
    octocode_runtime_base::response::key_order::order_rows(
        octocode_runtime_base::id::ToolId::LocalSearch,
        &mut structured,
    );
    for budget in [400, 600, 800, 1_200] {
        let mut options = octocode_runtime_base::response::page_model::ResponsePageOptions {
            response_chars: Some(budget),
            paging: true,
            ..Default::default()
        };
        let (mut declarations, mut hits) = (0, 0);
        loop {
            let page = octocode_runtime_base::response::pager::prepare(
                octocode_runtime_base::response::pager::ResponseInput {
                    tool: octocode_runtime_base::id::ToolId::LocalSearch,
                    structured: structured.clone(),
                    options: options.clone(),
                },
                &octocode_io::cancellation::Cancellation::new(),
            )
            .expect("a page");
            for part in page.value["results"].as_array().into_iter().flatten() {
                let Some(file) = part["data"]["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|file| file["path"] == "src/checks.rs")
                else {
                    continue;
                };
                declarations += file["declarations"].as_array().map_or(0, Vec::len);
                for hit in file["matches"].as_array().into_iter().flatten() {
                    hits += 1;
                    let owner = hit
                        .get("enclosing")
                        .or_else(|| hit.get("declaration"))
                        .and_then(serde_json::Value::as_u64)
                        .expect("enclosing or declaration");
                    assert!(
                        owner < declarations as u64,
                        "budget {budget}: hit names declaration {owner} before it arrives: {part}"
                    );
                }
            }
            match page.next {
                Some(next) => options.open(&next),
                None => break,
            }
        }
        assert_eq!((declarations, hits), (10, 10), "budget {budget}");
    }
}

#[test]
fn overlapping_context_windows_reconstruct_every_requested_source_line_once() {
    let root = tempfile::tempdir().expect("fixture");
    let source: Vec<String> = (1..=240)
        .map(|line| {
            if matches!(line % 11, 0 | 3 | 5 | 7) {
                format!("let needle_{line} = {line};")
            } else {
                format!("let other_{line} = {line};")
            }
        })
        .collect();
    fs::write(root.path().join("a.rs"), source.join("\n") + "\n").expect("source");
    for (before, after) in [(3, 3), (4, 0), (0, 4), (1, 5)] {
        let (_, pages) = walk_search(
            root.path(),
            serde_json::json!({"path":root.path(),"matchString":["needle"],"contextLines":{"before":before,"after":after}}),
            Some(2500),
        );
        assert!(pages.len() > 1);
        let mut seen = std::collections::BTreeMap::new();
        for page in &pages {
            for file in page["files"].as_array().expect("files") {
                for row in file["matches"].as_array().expect("matches") {
                    for line in row["value"].as_str().expect("value").lines() {
                        let row = octocode_runtime_base::response::numbered::numbered_row(line)
                            .expect("source coordinate");
                        let (number, text) =
                            (usize::try_from(row.line).expect("line number"), row.text);
                        assert_eq!(text, source[number - 1]);
                        // A hit line is a selected row, its context a context row.
                        assert_eq!(
                            row.mark == octocode_runtime_base::response::numbered::Mark::Selected,
                            text.contains("needle"),
                            "line {number}"
                        );
                        assert!(
                            seen.insert(number, text.to_owned()).is_none(),
                            "line {number} duplicated"
                        );
                    }
                }
            }
        }
        let expected: std::collections::BTreeSet<_> = source
            .iter()
            .enumerate()
            .filter(|(_, text)| text.contains("needle"))
            .flat_map(|(index, _)| {
                (index + 1).saturating_sub(before).max(1)..=(index + 1 + after).min(source.len())
            })
            .collect();
        assert_eq!(
            seen.keys()
                .copied()
                .collect::<std::collections::BTreeSet<_>>(),
            expected
        );
    }
}

/// A line a row holds whole (no longer than the smallest byte page of a
/// read) stays whole on a page whose budget it outgrows.
#[test]
fn complete_unicode_values_are_retained_even_when_larger_than_the_page_budget() {
    let root = tempfile::tempdir().expect("fixture");
    let source = format!("needle {} END_OF_EVIDENCE\n", "λ🦀text ".repeat(350));
    assert!(source.len() <= octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE);
    assert!(octocode_engine::json_size::string_body_units(&source) > 2500);
    fs::write(root.path().join("a.txt"), &source).expect("source");
    let (policy, security) = policy_for(root.path());
    let q = ls_query(
        serde_json::json!({"path":root.path(),"matchString":["needle"]}),
        None,
    );
    let found = search_in(&q, &policy, &security, Some(2500)).expect("search");
    let serialized = serde_json::to_value(&found).expect("result");
    octocode_runtime_base::contracts::validate_output(
        "localSearch",
        &serde_json::json!({"results": [{"index": 0, "data": {"files": serialized["files"]}}]}),
    )
    .expect("complete match evidence satisfies the core contract");
    let shown = &serialized["files"][0]["matches"][0];
    assert_eq!(shown["value"], source.trim_end());
    assert!(shown.get("clipped").is_none());
    assert!(serialized["next"].get("expandValues").is_none());
}

#[test]
fn long_match_only_spans_page_once_with_complete_values_and_distinct_columns() {
    let root = tempfile::tempdir().expect("fixture");
    let first = "λ".repeat(3_000);
    let second = "🦀".repeat(1_000);
    fs::write(
        root.path().join("spans.txt"),
        format!("{first} gap {second}\n"),
    )
    .expect("source");
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["[λ🦀]+"],"regexEngine":"rust","view":"matchOnly"}),
        Some(2500),
    );
    assert_eq!(walk.rows.len(), 2);
    assert!(pages.len() > 1);
    let mut spans = pages
        .iter()
        .flat_map(|page| page["files"].as_array().expect("files"))
        .flat_map(|file| file["matches"].as_array().expect("matches"))
        .map(|row| {
            (
                row["column"].as_u64().expect("column"),
                row["value"].as_str().expect("value").to_owned(),
            )
        })
        .collect::<Vec<_>>();
    spans.sort_by_key(|(column, _)| *column);
    assert_eq!(spans, vec![(1, first), (3006, second)]);
}

#[test]
fn every_page_keeps_enclosing_declaration_coordinates() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("a.rs"), let_heavy_rust("handler", 60)).expect("source");
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["let "]}),
        Some(3000),
    );
    assert_eq!(walk.rows.len(), 300);
    for page in &pages {
        for file in page["files"].as_array().expect("files") {
            for index in 0..file["matches"].as_array().expect("matches").len() {
                let owner = owner_of(file, index).expect("declaration");
                let line = file["matches"][index]["line"].as_u64().expect("hit line");
                assert!(owner["line"].as_u64().expect("declaration start") <= line);
                assert!(owner["endLine"].as_u64().expect("declaration end") >= line);
                assert!(
                    owner["symbolName"]
                        .as_str()
                        .expect("name")
                        .starts_with("handler_")
                );
            }
        }
    }
}

/// Declaring hits walked over several pages: every hit arrives once, and
/// each names, on its own page, the declaration it declares with its end.
#[test]
fn every_page_names_the_declaration_each_declaring_hit_declares() {
    const FUNCTIONS: usize = 60;
    let root = tempfile::tempdir().expect("fixture");
    fs::write(
        root.path().join("a.rs"),
        let_heavy_rust("handler", FUNCTIONS),
    )
    .expect("source");
    let (walk, pages) = walk_search(
        root.path(),
        serde_json::json!({"path":root.path(),"matchString":["handler_"]}),
        Some(3000),
    );
    assert_eq!(walk.rows.len(), FUNCTIONS);
    assert!(pages.len() > 1, "the walk pages");
    let mut seen = std::collections::BTreeSet::new();
    for page in &pages {
        for file in page["files"].as_array().expect("files") {
            for row in file["matches"].as_array().expect("matches") {
                let line = row["line"].as_u64().expect("hit line");
                let index = row["declaration"].as_u64().expect("a declaration index");
                let declared = &file["declarations"][usize::try_from(index).expect("index")];
                assert_eq!(declared["line"], line, "{page}");
                assert!(declared["endLine"].as_u64().expect("end") > line, "{page}");
                assert!(row.get("enclosing").is_none(), "{page}");
                assert!(seen.insert(line), "line {line} arrives once");
            }
        }
    }
    assert_eq!(seen.len(), FUNCTIONS);
}

/// Hits in one declaration share its entry, and the entry states it whole.
#[test]
fn a_file_lists_each_declaration_once_and_hits_name_it_by_index() {
    let files = [(
        "a.rs",
        "fn first() {\n    needle();\n    needle();\n}\nfn second() {\n    needle();\n}\n",
    )];
    let result = search_fixture(
        &files,
        ls_query(json_fixture(r#"{"matchString": ["needle"]}"#), None),
    );
    let file = &result["files"][0];
    let declarations = file["declarations"].as_array().expect("declarations");
    assert_eq!(declarations.len(), 2, "{result}");
    assert_eq!(declarations[0]["symbolName"], "first");
    assert_eq!(declarations[0]["line"], 1);
    assert_eq!(declarations[0]["endLine"], 4);
    assert_eq!(declarations[1]["symbolName"], "second");
    let owners = file["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .map(|row| row["enclosing"].as_u64().expect("index"))
        .collect::<Vec<_>>();
    assert_eq!(owners, [0, 0, 1]);
}

/// `matchOnly` selects each hit's text and place; the content view is the one
/// that names its enclosing declaration.
#[test]
fn match_only_rows_name_no_enclosing_declaration() {
    let files = [("a.rs", "fn owner() {\n    needle();\n}\n")];
    let row = |view: &str| {
        let result = search_fixture(
            &files,
            ls_query(
                serde_json::json!({"matchString":["needle"],"view":view}),
                None,
            ),
        );
        result["files"][0]["matches"][0].clone()
    };
    assert_eq!(row("content")["enclosing"], 0);
    let hit = row("matchOnly");
    // The span is the request's one term: it states only where it is.
    assert!(hit.get("value").is_none(), "{hit}");
    assert_eq!(read_value(&hit, "needle"), "needle");
    assert_eq!(hit["line"], 2);
    assert_eq!(hit["column"], 5);
    assert!(hit.get("enclosing").is_none(), "{hit}");
}

mod large_scan;

/// A multiline search walked one row a page: every hit is reached exactly
/// once, one-line hits on adjacent lines as one hit each, a match over lines
/// 3-4 as one row stating `endLine` 4; with context, a merged window names
/// its hits in `matchedLines` and the walk still reaches each once.
#[test]
fn a_multiline_walk_reaches_every_hit_and_match_extent_once() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(
        root.path().join("a.txt"),
        "x one\nx two\nfold(\n  y x\nx three\nmid\nx four\n",
    )
    .expect("file");
    for (pattern, hits, extents) in [
        (r"\bx\b|zz\n", vec![1, 2, 4, 5, 7], vec![]),
        (r"fold\(\n.*|\bx\b", vec![1, 2, 3, 5, 7], vec![(3, 4)]),
    ] {
        for before in [0, 1] {
            let (_, pages) = walk_search(
                root.path(),
                serde_json::json!({"path":root.path(),"matchString":[pattern],
                    "regexEngine":"rust","multiline":"on",
                    "contextLines":{"before":before,"after":0}}),
                // The smallest window: one row a page.
                Some(1),
            );
            let (mut seen, mut spans) = (Vec::new(), Vec::new());
            for page in &pages {
                for file in page["files"].as_array().into_iter().flatten() {
                    for row in file["matches"].as_array().into_iter().flatten() {
                        let line = row["line"].as_u64().expect("line");
                        if let Some(end) = row["endLine"].as_u64() {
                            spans.push((line, end));
                        }
                        match row["matchedLines"].as_array() {
                            Some(lines) => {
                                seen.extend(lines.iter().filter_map(serde_json::Value::as_u64));
                            }
                            None => seen.push(line),
                        }
                    }
                }
            }
            seen.sort_unstable();
            assert_eq!(seen, hits, "{pattern} before {before}: {pages:?}");
            assert_eq!(spans, extents, "{pattern} before {before}: {pages:?}");
            assert!(pages.len() > 1, "the walk must cross pages");
        }
    }
}

/// A page the window cuts names the page after it: wherever the cut falls
/// (inside a file, between files), the hits a page leaves out are reached
/// through its `next.nextPage`, never only through the response pager, so a
/// reader of the row (a clasify source) walks every hit once.
#[test]
fn a_page_cut_by_its_window_names_its_next_page() {
    let root = tempfile::tempdir().expect("fixture");
    let pad = "x".repeat(700);
    let body: String = (1..=6)
        .map(|line| format!("needle entry {line} {pad}\n"))
        .collect();
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs::write(root.path().join(name), &body).expect("file");
    }
    let total = 18;
    for window in [3_000, 8_000, 12_000] {
        let (policy, security) = policy_for(root.path());
        let mut request = ls_query(
            serde_json::json!({"path": root.path().to_string_lossy().into_owned(),
                "matchString": ["needle"]}),
            None,
        );
        let mut seen = 0;
        let mut pages = 0;
        loop {
            let result = search_in(&request, &policy, &security, Some(window)).expect("search");
            let row = result.to_row().expect("row");
            let shown: usize = row["files"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|file| file["matches"].as_array().map_or(0, Vec::len))
                .sum();
            seen += shown;
            pages += 1;
            assert!(shown > 0 && pages <= total, "window {window}: {row}");
            match crate::test_support::next_page(&result) {
                Some(next) => request = next,
                None => break,
            }
        }
        assert_eq!(seen, total, "window {window}: {pages} page(s)");
    }
}
