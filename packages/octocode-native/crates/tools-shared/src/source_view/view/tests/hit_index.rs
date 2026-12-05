//! A `matchString` read whose windows do not fit its first page, and are
//! wider than its hit lines (`contextLines`, `block`), leads with every hit
//! line's number, each run of hits inside one declaration as a span row
//! with the hits as its tag (`S-E:name (hits a, b)`, a run outside any
//! declaration `F:(hits a, b)`), under the `[hits]` marker line, when that
//! block takes at most half the page: no line text twice. The windows then
//! page as before, so the walk still reads every window once; a read of
//! several patterns states the hits of each. A read with no context and no
//! block leads with nothing: its windows are its hit lines.
use super::*;

fn source() -> String {
    let mut source = String::from("// header\nconst top = value + 7;\n");
    for i in 0..120 {
        source.push_str(&format!(
            "function f{i}(value: number) {{\n  const a = value + {i};\n\n  return a; // {}\n}}\n",
            "the hit line carries a long note, so its windows overflow a page ".repeat(3)
        ));
    }
    source
}

fn read(q: &LocalFetchQuery, window: usize) -> LocalFetchResult {
    process_fetched_content(
        q,
        source().as_bytes(),
        Path::new("/fixture/app.ts"),
        &SourceFacts {
            window: Some(window),
            ..SourceFacts::default()
        },
        &ContentSecurity::new(),
        &NeverCancel,
    )
}

fn matching(patterns: &[&str]) -> LocalFetchQuery {
    query(json!({"matchString": patterns, "contextLines": {"before": 1, "after": 1}}))
}

/// Every page's text of a walk, and the first page.
fn walk_pages(q: LocalFetchQuery, window: usize) -> (LocalFetchResult, String) {
    let first = read(&q, window);
    let mut joined = first.content.clone().expect("content");
    let mut next = first.next.clone().and_then(|next| next.continue_window);
    while let Some(call) = next {
        let page = read(&call.query, window);
        assert!(
            page.outline.is_none(),
            "only the first page leads: {page:?}"
        );
        joined.push_str(page.content.as_deref().expect("content"));
        next = page.next.and_then(|next| next.continue_window);
    }
    (first, joined)
}

/// The source lines a `[hits]` block lists, in order, checking each row is
/// a span row (`S-E:name (hits a, b)`, or `F:(hits a, b)` outside any
/// declaration) whose span holds its hits: the grammar of every outline row,
/// so a reader of the block never takes a row for a context row.
fn listed_hits(block: &str) -> Vec<usize> {
    let mut rows = block.lines();
    assert_eq!(rows.next(), Some(HITS_MARKER), "{block}");
    let mut listed = Vec::new();
    for row in rows {
        assert!(!row.contains('\t'), "no row reads as a source row: {row}");
        let (start, end, text) =
            octocode_runtime_base::response::numbered::span_row(row).expect("a span row");
        let numbers = text
            .strip_suffix(')')
            .and_then(|text| text.rsplit_once("(hits "))
            .map(|(_, numbers)| numbers)
            .unwrap_or_else(|| panic!("hits as the row's tag: {row}"));
        let first = listed.len();
        for number in numbers.split(", ") {
            let line: usize = number.parse().expect("a line number");
            let line_u64 = line as u64;
            assert!(
                line_u64 >= start && line_u64 <= end.unwrap_or(line_u64),
                "{row}"
            );
            listed.push(line);
        }
        if end.is_none() {
            // A run outside any declaration is named by its first hit.
            assert_eq!(listed[first] as u64, start, "{row}");
        }
    }
    listed
}

#[test]
fn an_overflowing_match_read_lists_every_hit_line_number_under_its_declaration() {
    let text = source();
    let lines: Vec<&str> = text.lines().collect();
    let patterns = ["return a", "value + 7"];
    let hits: Vec<usize> = (1..=lines.len())
        .filter(|&n| patterns.iter().any(|p| lines[n - 1].contains(p)))
        .collect();
    let window = 6_000;
    let (first, joined) = walk_pages(matching(&patterns), window);
    let index = first.outline.as_deref().expect("a hit index");
    assert!(
        octocode_engine::json_size::string_body_units(index)
            <= octocode_runtime_base::response::page_windows::row_window(Some(window)) / 2,
        "the block takes at most half the page"
    );
    assert_eq!(listed_hits(index), hits, "every hit once, in file order");
    // The windows still walk once, as a read that fits one page shows them
    // (a page cut at a gap leaves out the marker at its edge).
    let whole = read(&matching(&patterns), 1_000_000);
    assert!(whole.outline.is_none(), "{whole:?}");
    let rows = |text: &str| {
        text.split_inclusive('\n')
            .filter(|record| !octocode_runtime_base::response::numbered::is_separator(record))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&joined), rows(&whole.content.expect("windows")));
    // Each pattern's hits are stated, so a flooding pattern shows.
    let per_pattern = |pattern: &str| lines.iter().filter(|line| line.contains(pattern)).count();
    let stated = format!(
        "Hit lines per matchString entry: \"return a\" {}, \"value + 7\" {}.",
        per_pattern("return a"),
        per_pattern("value + 7")
    );
    assert!(first.warnings.contains(&stated), "{:?}", first.warnings);
}

/// A match read that fits its page leads with nothing; one of a single
/// pattern states no counts; one with no context and no block leads with
/// nothing (its windows are its hit lines, listed once); one whose hit list
/// would take more than half its page leads with nothing.
#[test]
fn a_match_read_that_fits_or_has_no_context_leads_with_nothing() {
    let fits = read(&matching(&["value + 7"]), 1_000_000);
    assert!(fits.outline.is_none() && fits.next.is_none(), "{fits:?}");
    let one = read(&matching(&["return a"]), 6_000);
    assert!(one.outline.is_some(), "{one:?}");
    assert!(
        !one.warnings
            .iter()
            .any(|warning| warning.starts_with("Hit lines per")),
        "{:?}",
        one.warnings
    );
    let bare = query(json!({"matchString": ["return a"]}));
    let (first, joined) = walk_pages(bare, 1_000);
    assert!(first.outline.is_none(), "{first:?}");
    assert_eq!(joined.matches("return a").count(), 120, "each hit once");
    let crowded = read(&matching(&["return a"]), 1_000);
    assert!(crowded.outline.is_none(), "{crowded:?}");
}

/// A hit is never left out as an empty line: a page whose every line is a
/// hit still names them when a window holds an empty one inside it, so
/// publication shows it.
#[test]
fn an_empty_hit_inside_a_window_is_shown() {
    let source = "x\na\n\n\n\nb\ny\n";
    let q =
        query(json!({"matchString": ["a\n\n\n\nb"], "contextLines": {"before": 0, "after": 0}}));
    let read = process_fetched_content(
        &q,
        source.as_bytes(),
        Path::new("/fixture/app.ts"),
        &SourceFacts::default(),
        &ContentSecurity::new(),
        &NeverCancel,
    );
    assert_eq!(read.matched_lines, [2, 3, 4, 5, 6], "{read:?}");
    let mut page =
        json!({"results": [{"index": 0, "data": serde_json::to_value(&read).expect("row")}]});
    octocode_runtime_base::response::numbered::number_read_rows(
        octocode_runtime_base::id::ToolId::LocalFetch,
        &mut page,
    );
    assert_eq!(
        page["results"][0]["data"]["content"],
        octocode_runtime_base::response::numbered::fixture_rows("2\ta\n3\t\n4\t\n5\t\n6\tb\n")
    );
}
