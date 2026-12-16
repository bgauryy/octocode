use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::test_support::Fixture;
use octocode_test_support::json_fixture;

/// The chunk the chunked walks below read in: small, so a walk past several
/// chunks is a small tree. Production reads [`NODE_CHUNK`] nodes at a time.
const TEST_CHUNK: u32 = 2_000;

fn inspected(text: &str, limit: u32) -> octocode_syntax::structural::SyntaxTreeInspectResult {
    octocode_syntax::structural::inspect_with_extension(
        text,
        "fixture.ts",
        None,
        Some(SyntaxTreeInspectOptions {
            named_only: Some(true),
            node_limit: Some(limit),
            ..Default::default()
        }),
    )
}

#[test]
fn replays_preserve_the_first_census_and_reject_a_missing_numbered_window() {
    let full = inspected("let value = 1;\nlet other = 2;\n", 100);
    assert!(full.nodes.len() > 4);
    let mut first = full.clone();
    first.nodes.truncate(2);
    first.total_nodes = 4;
    first.next_offset = Some(2);
    first.status = "partial".into();
    let observed = view_snapshot("same-raw-source", &first);
    assert_ne!(
        observed,
        view_snapshot("same-raw-source", &full),
        "a cold changed census cannot silently continue"
    );
    let mut replay = full.clone();
    replay.nodes = full.nodes[2..4].to_vec();
    let mut missing = replay.clone();
    missing.nodes.pop();
    let error = append_observed_window(&mut first, missing, 2, 2).expect_err("missing evidence");
    assert_eq!(error.code, ErrorCode::ScopeTooBroad);
    assert_eq!(first.nodes.len(), 2);
    append_observed_window(&mut first, replay, 2, 2).expect("same observed window");
    assert_eq!(first.total_nodes, 4);
    assert_eq!(
        first.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        vec![0, 1, 2, 3]
    );
    assert_eq!(first.next_offset, None);
    assert_eq!(first.status, "partial");
    assert_eq!(
        observed,
        view_snapshot("same-raw-source", &first),
        "materializing known rows preserves identity"
    );
}

#[test]
fn plain_windows_cover_every_node_once_and_price_each_only_once() {
    let result = inspected(&"let item = 1;\n".repeat(50), NODE_CHUNK);
    let total = result.nodes.len();
    let mut prices = pricing::Prices::default();
    let before = pricing::priced_nodes();
    let windows =
        pricing::plain_windows(&result, &mut prices, (0, 400), &NeverCancel).expect("windows");
    assert!(windows.len() > 1, "{windows:?}");
    assert_eq!(windows[0].start, 0);
    assert_eq!(windows[windows.len() - 1].end, total);
    assert!(windows.windows(2).all(|pair| pair[0].end == pair[1].start));
    assert_eq!(pricing::priced_nodes() - before, total);
    assert_eq!(
        pricing::plain_windows(&result, &mut prices, (0, 400), &NeverCancel).expect("repeat"),
        windows
    );
    assert_eq!(
        pricing::priced_nodes() - before,
        total,
        "a later chunk reprices nothing"
    );
}

#[test]
fn tiny_windows_price_a_large_chunk_without_allocating_each_closure_again() {
    let text = "let item = 1;\n".repeat(TEST_CHUNK as usize / 4 + 100);
    let result = inspected(&text, TEST_CHUNK);
    assert_eq!(result.nodes.len(), TEST_CHUNK as usize);
    let stop = || false;
    let mut maps = super::super::source::mapping_budget(
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &stop,
    );
    let admitted = octocode_engine::text::analysis::AdmittedSource::from_bytes(
        text.as_bytes(),
        "fixture.ts",
        &mut maps,
    )
    .expect("admitted");
    let mut prices = pricing::Prices::default();
    let windows = pricing::windows(
        &result,
        &mut prices,
        &admitted,
        &mut maps,
        (0, 1),
        &NeverCancel,
    )
    .expect("small atomic pages fit retained-state limits");
    assert_eq!(windows.len(), TEST_CHUNK as usize);
    assert!(
        windows
            .iter()
            .enumerate()
            .all(|(at, window)| *window == (at..at + 1))
    );
}

#[test]
fn recovered_trees_continue_beyond_the_materialized_chunk_without_repricing_old_nodes() {
    let root = Fixture::new();
    let lines = 3 * TEST_CHUNK as usize / 4 + 100;
    let text = format!("{}function (", "let item = 1;\n".repeat(lines));
    root.write("recovered.ts", &text);
    let path = root.0.join("recovered.ts");
    let stop = || false;
    let mut maps = super::super::source::mapping_budget(
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &stop,
    );
    let admitted =
        super::super::source::admitted(&path, text.as_bytes(), &mut maps).expect("admitted");
    let source = Source {
        admitted: &admitted,
        content: admitted.text(),
        path: &path,
        extension: None,
        node_chunk: TEST_CHUNK,
    };
    let budget = 131_072;
    let snapshot = path.to_string_lossy().into_owned();
    let mut offset = 0usize;
    let mut previous = 0;
    let mut pages = Vec::new();
    let before = pricing::priced_nodes();
    let read = |offset: usize| -> TreePage {
        let mut query = json!({"operation":"syntaxTree", "path":path, "includeProvenance":true});
        if offset > 0 {
            query["rowOffset"] = json!(offset);
        }
        let query: StructureSearchQuerySyntaxTreeFile =
            serde_json::from_value(query).expect("query");
        let mut maps = super::super::source::mapping_budget(
            &octocode_runtime_base::execution::cancel::NeverCancel,
            &stop,
        );
        read_page(
            SyntaxQuery::File(&query),
            &source,
            budget,
            &snapshot,
            &mut maps,
            &NeverCancel,
        )
        .expect("continued tree")
    };
    loop {
        let page = read(offset);
        let walked = WALKS
            .get(&snapshot, "", std::sync::Arc::clone)
            .expect("bounded walk memo");
        assert_eq!(walked.r.status, "partial");
        assert!(walked.r.nodes.len() >= previous);
        assert_eq!(
            pricing::priced_nodes() - before,
            walked.r.nodes.len(),
            "each newly read node priced once"
        );
        let rows = page
            .r
            .nodes
            .iter()
            .map(render::node_page_row)
            .collect::<Vec<_>>();
        pages.push((offset, rows));
        previous = walked.r.nodes.len();
        let Some(next) = page.next else {
            assert!(walked.r.total_nodes > 3 * TEST_CHUNK);
            assert_eq!(walked.r.nodes.len(), walked.r.total_nodes as usize);
            assert!(
                walked
                    .r
                    .nodes
                    .iter()
                    .enumerate()
                    .all(|(at, node)| node.id == at as u32)
            );
            break;
        };
        assert!(next > offset, "a walk always moves");
        offset = next;
    }
    // Every node once, in order, across the pages.
    let listed = pages.iter().map(|(_, rows)| rows.len()).sum::<usize>();
    assert_eq!(listed, previous);
    // A cold late page (no kept walk) reads the same rows.
    let (late, expected) = pages.last().expect("a page").clone();
    WALKS.evict(&snapshot);
    let priced_before = pricing::priced_nodes();
    let cold = read(late);
    assert_eq!(
        cold.r
            .nodes
            .iter()
            .map(render::node_page_row)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(pricing::priced_nodes() - priced_before, previous);
}

/// Every rendered page of `text`'s syntax tree, read at `budget` characters.
fn rendered_pages(text: &str, budget: usize) -> Vec<Value> {
    let root = Fixture::new();
    root.write("tree.py", text);
    let path = root.0.join("tree.py");
    let stop = || false;
    let mut maps = super::super::source::mapping_budget(&NeverCancel, &stop);
    let admitted =
        super::super::source::admitted(&path, text.as_bytes(), &mut maps).expect("admitted");
    let source = Source {
        admitted: &admitted,
        content: admitted.text(),
        path: &path,
        extension: None,
        node_chunk: TEST_CHUNK,
    };
    let snapshot = path.to_string_lossy().into_owned();
    let mut pages = Vec::new();
    let mut offset = 0;
    loop {
        let mut query = json!({"operation":"syntaxTree", "path":path});
        if offset > 0 {
            query["rowOffset"] = json!(offset);
        }
        let query: StructureSearchQuerySyntaxTreeFile =
            serde_json::from_value(query).expect("query");
        let mut maps = super::super::source::mapping_budget(&NeverCancel, &stop);
        let query = SyntaxQuery::File(&query);
        let page =
            read_page(query, &source, budget, &snapshot, &mut maps, &NeverCancel).expect("page");
        let next = page.next;
        pages.push(render_tree_page(query, Some("tree.py"), &page, &snapshot));
        let Some(next) = next else {
            return pages;
        };
        offset = next;
    }
}

/// A recovered parse walks the whole tree: the row is partial for
/// `parseRecovered`, stated as that reason alone. No limit ended the
/// listing, and no diagnostic row repeats the reason.
#[test]
fn a_recovered_parse_is_partial_once_and_no_terminal_limit() {
    let pages = rendered_pages(
        "def f(x):\n    return x + (\n\ndef g(y):\n    return y(1)\n",
        131_072,
    );
    let [row] = pages.as_slice() else {
        panic!("one page: {pages:?}");
    };
    assert_eq!(row["isPartial"], true, "{row}");
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["parseRecovered"]"#),
        "{row}"
    );
    assert_eq!(row.get("terminalLimit"), None, "{row}");
    assert_eq!(row.get("diagnostics"), None, "{row}");
    assert_eq!(row.get("warnings"), None, "{row}");
    assert_eq!(row.get("calls"), None, "{row}");
}

/// Across pages every page names the recovery: a page read alone says why
/// it is partial, and no page says `isPartial` without a reason.
#[test]
fn a_recovered_parse_over_several_pages_states_its_reason_on_every_page() {
    let text = format!("{}def broken(:\n", "value = 1\n".repeat(200));
    let pages = rendered_pages(&text, 2_000);
    assert!(pages.len() > 2, "{}", pages.len());
    let last = pages.len() - 1;
    for (at, row) in pages.iter().enumerate() {
        assert_eq!(row["isPartial"], true, "page {at}: {row}");
        assert_eq!(row.get("terminalLimit"), None, "page {at}: {row}");
        assert_eq!(row.get("diagnostics"), None, "page {at}: {row}");
        assert_eq!(
            row["partialReasons"],
            json_fixture(r#"["parseRecovered"]"#),
            "page {at}: {row}"
        );
        assert_eq!(row["calls"]["nextPage"].is_object(), at != last, "{row}");
    }
}

/// A whole tree over several pages is pagination, not partial coverage:
/// no page says `isPartial` beside `hasMore`; page 1 alone names the tree's
/// size and how to read part of it (`line`), and every node comes once.
#[test]
fn a_whole_tree_over_pages_is_never_partial_and_page_one_names_line() {
    let text = "value = 1\n".repeat(200);
    let pages = rendered_pages(&text, 2_000);
    assert!(pages.len() > 2, "{}", pages.len());
    let mut ids = std::collections::BTreeSet::new();
    let total = pages[0]["pagination"]["total"].as_u64().expect("a total") as usize;
    for (at, row) in pages.iter().enumerate() {
        assert!(
            row.get("isPartial") != Some(&json!(true)),
            "page {at}: {row}"
        );
        assert!(row.get("partialReasons").is_none(), "page {at}: {row}");
        let notices = row["notices"].as_array().map_or(0, Vec::len);
        let names_line = row["notices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|notice| notice.contains(&total.to_string()) && notice.contains("line"));
        assert_eq!(names_line, at == 0, "page {at}: {row}");
        assert_eq!(notices, usize::from(at == 0), "page {at}: {row}");
        for node in row["nodes"].as_array().expect("nodes") {
            let id = node.as_str().expect("node row");
            assert!(ids.insert(id.to_owned()), "a node repeats: {id}");
        }
    }
    assert_eq!(ids.len(), total);
    // A tree that fits one page names nothing.
    let [one] = rendered_pages("value = 1\n", 131_072)
        .try_into()
        .expect("one page");
    assert!(one.get("notices").is_none(), "{one}");
}

/// A walk the deadline stopped is a terminal limit: nodes past it are on no
/// page, and its diagnostic keeps the recovery that reaches them.
#[test]
fn a_walk_cut_by_its_deadline_stays_a_terminal_limit_with_its_recovery() {
    let root = Fixture::new();
    let text = "def f(x):\n    return x + (\n";
    root.write("tree.py", text);
    let path = root.0.join("tree.py");
    let stop = || false;
    let mut maps = super::super::source::mapping_budget(&NeverCancel, &stop);
    let admitted =
        super::super::source::admitted(&path, text.as_bytes(), &mut maps).expect("admitted");
    let source = Source {
        admitted: &admitted,
        content: admitted.text(),
        path: &path,
        extension: None,
        node_chunk: TEST_CHUNK,
    };
    let snapshot = format!("{}#deadline", path.to_string_lossy());
    let query: StructureSearchQuerySyntaxTreeFile =
        serde_json::from_value(json!({"operation":"syntaxTree", "path":path})).expect("query");
    let query = SyntaxQuery::File(&query);
    let mut page =
        read_page(query, &source, 131_072, &snapshot, &mut maps, &NeverCancel).expect("page");
    for diagnostic in &mut page.r.diagnostics {
        diagnostic.code = "syntaxTree.budget.deadline".into();
    }
    let row = render_tree_page(query, Some("tree.py"), &page, &snapshot);
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["deadline"]"#),
        "{row}"
    );
    assert_eq!(row["terminalLimit"], true, "{row}");
    let [diagnostic] = row["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .as_slice()
    else {
        panic!("one diagnostic: {row}");
    };
    assert!(diagnostic["recovery"].is_string(), "{row}");
}

/// Without provenance a node row is its line alone: a page spends its
/// window on node lines, none of it on a wrapper per row, so it holds more
/// nodes than the same window would of one-field objects.
#[test]
fn a_plain_tree_page_spends_its_window_on_node_lines_not_wrappers() {
    let text = (0..400)
        .map(|at| format!("value_{at} = call_{at}(left_{at}, right_{at})\n"))
        .collect::<String>();
    let budget = 19_000;
    let pages = rendered_pages(&text, budget);
    assert!(pages.len() > 1, "{}", pages.len());
    let units = |value: &Value| octocode_engine::json_size::utf16_units(value).unwrap_or(0);
    let lines = pages
        .iter()
        .flat_map(|page| page["nodes"].as_array().expect("nodes"))
        .map(|node| node.as_str().expect("a plain node line"))
        .collect::<Vec<_>>();
    // What the same lines cost as one-field objects, cut by the same window.
    let wrapped = |line: &&str| units(&json!({ "node": line })) + 1;
    let mut used = 0;
    let wrapped_first = lines
        .iter()
        .take_while(|line| {
            used += wrapped(line);
            used <= budget
        })
        .count();
    let first = pages[0]["nodes"].as_array().expect("nodes");
    assert!(
        first.len() > wrapped_first,
        "{} plain rows, {wrapped_first} wrapped",
        first.len()
    );
    let plain = units(&pages[0]["nodes"]);
    let as_objects = units(&json!(
        first
            .iter()
            .map(|line| json!({ "node": line }))
            .collect::<Vec<_>>()
    ));
    assert!(plain <= budget, "{plain}");
    assert!(as_objects > plain, "{as_objects} {plain}");
}

/// Every node string reads back to its node's span: a node on one line
/// states that line once (`L:C-C`), a node over several states both
/// (`L:C-L:C`); nothing else in the row changes.
#[test]
fn a_node_on_one_line_states_its_line_once() {
    let tree = inspected("export function f(a: number) {\n  return a + 1;\n}\n", 100);
    let (mut one, mut several) = (0, 0);
    for node in &tree.nodes {
        let row = super::render::plain_node_row(node);
        let row = row.as_str().expect("a plain row");
        let span = row.split(' ').nth(2).expect("a span");
        let (start, end) = span.split_once('-').expect("start-end");
        let (start_line, start_column) = start.split_once(':').expect("line:column");
        let (end_line, end_column) = end.split_once(':').unwrap_or((start_line, end));
        let read = [start_line, start_column, end_line, end_column]
            .map(|part| part.parse::<u32>().expect("a number"));
        assert_eq!(read[0], node.start_line, "{row}");
        assert_eq!(read[2], node.end_line, "{row}");
        assert_eq!(
            read[1],
            octocode_runtime_base::num::one_based_column(node.start_column),
            "{row}"
        );
        assert_eq!(
            read[3],
            octocode_runtime_base::num::one_based_column(node.end_column),
            "{row}"
        );
        if node.start_line == node.end_line {
            one += 1;
            assert!(!end.contains(':'), "one line, stated once: {row}");
        } else {
            several += 1;
            assert!(end.contains(':'), "several lines, both stated: {row}");
        }
    }
    assert!(
        one > 0 && several > 0,
        "the fixture holds both: {:?}",
        tree.nodes.len()
    );
}
