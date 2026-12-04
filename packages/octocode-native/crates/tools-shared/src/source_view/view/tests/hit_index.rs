//! A `matchString` read whose windows do not fit its first page leads with
//! every hit: one row per hit line (`N\t<line>`), each run of hits inside one
//! declaration behind that declaration's head row (`S-E\t<head>`, as
//! `view:"symbols"` gives it). The windows then page as before, so the walk
//! still reads every window once; a read of several patterns states the
//! hits of each.
use super::*;

fn source() -> String {
    let mut source = String::from("// header\nconst top = value + 7;\n");
    for i in 0..120 {
        source.push_str(&format!(
            "function f{i}(value: number) {{\n  const a = value + {i};\n\n  return a;\n}}\n"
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

#[test]
fn an_overflowing_match_read_lists_every_hit_with_its_declaration_first() {
    let text = source();
    let lines: Vec<&str> = text.lines().collect();
    let patterns = ["return a", "value + 7"];
    let hits: Vec<usize> = (1..=lines.len())
        .filter(|&n| patterns.iter().any(|p| lines[n - 1].contains(p)))
        .collect();
    let (first, joined) = walk_pages(matching(&patterns), 2_000);
    let index = first.outline.as_deref().expect("a hit index");
    // One row per hit, each its own source line; a span row heads the hits
    // inside a declaration, and names the declaration's own head line.
    let mut listed = Vec::new();
    let mut span: Option<(usize, usize)> = None;
    for row in index.lines() {
        let (gutter, row_text) = row.split_once('\t').expect("a gutter");
        match gutter.split_once('-') {
            Some((start, end)) => {
                let (start, end): (usize, usize) =
                    (start.parse().expect("start"), end.parse().expect("end"));
                assert_eq!(row_text, lines[start - 1], "{row}");
                span = Some((start, end));
                if hits.contains(&start) {
                    listed.push(start);
                }
            }
            None => {
                let line: usize = gutter.parse().expect("line");
                assert_eq!(row_text, lines[line - 1], "{row}");
                if let Some((start, end)) = span.filter(|_| line > 2) {
                    assert!((start..=end).contains(&line), "{row} outside {start}-{end}");
                }
                listed.push(line);
            }
        }
    }
    assert_eq!(listed, hits, "every hit once, in file order");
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

/// A match read that fits its page, or of one pattern, states no counts; a
/// read that fits leads with nothing.
#[test]
fn a_match_read_that_fits_leads_with_nothing() {
    let fits = read(&matching(&["value + 7"]), 1_000_000);
    assert!(fits.outline.is_none() && fits.next.is_none(), "{fits:?}");
    let one = read(&matching(&["return a"]), 2_000);
    assert!(one.outline.is_some(), "{one:?}");
    assert!(
        !one.warnings
            .iter()
            .any(|warning| warning.starts_with("Hit lines per")),
        "{:?}",
        one.warnings
    );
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
        "2\ta\n3\t\n4\t\n5\t\n6\tb\n"
    );
}
