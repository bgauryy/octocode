//! A whole read over its page leads with the file's outline: the outline
//! rides beside the page's lines (`outline`, which publication places ahead
//! of them), the head of the file fills the rest of the page, and the walk
//! from there still reads every line once.
use super::*;

/// `count` functions of four lines each, behind a short header: a source
/// whose outline is a fraction of its text.
fn declared(count: usize) -> String {
    let mut source = String::from("// header\n\n");
    for i in 0..count {
        source.push_str(&format!(
            "function f{i}(value: number) {{\n  const a = value + {i};\n\n  return a;\n}}\n"
        ));
    }
    source
}

fn fetch_as(source: &str, path: &str, q: &LocalFetchQuery, window: usize) -> LocalFetchResult {
    process_fetched_content(
        q,
        source.as_bytes(),
        Path::new(path),
        &SourceFacts {
            window: Some(window),
            ..SourceFacts::default()
        },
        &ContentSecurity::new(),
        &NeverCancel,
    )
}

fn plain(path: &str) -> LocalFetchQuery {
    serde_json::from_value(json!({ "path": path })).expect("query")
}

/// The outline `view:"symbols"` gives for the same source.
fn symbols_of(source: &str, path: &str) -> String {
    let q: LocalFetchQuery =
        serde_json::from_value(json!({"path": path, "view": "symbols"})).expect("query");
    fetch_as(source, path, &q, 1_000_000)
        .content
        .expect("outline")
}

#[test]
fn a_whole_read_over_its_page_leads_with_the_outline_and_walks_every_line_once() {
    let source = declared(300);
    let outline = symbols_of(&source, "/fixture/app.ts");
    // At 1,500 chars the outline alone is over the page: the row is wider
    // than its share and the response pager splits it, without loss.
    for window in [1_500, 26_000] {
        let mut q = plain("/fixture/app.ts");
        let mut joined = String::new();
        let mut pages = 0;
        loop {
            let page = fetch_as(&source, "/fixture/app.ts", &q, window);
            assert!(page.error.is_none(), "{page:?}");
            let first = pages == 0;
            // The first page alone states the outline, whole, as the
            // symbols view gives it; its text is the file's head.
            assert_eq!(page.outline.as_deref(), first.then_some(outline.as_str()));
            if first {
                assert!(
                    page.content
                        .as_deref()
                        .is_some_and(|text| source.starts_with(text))
                );
                let row = serde_json::to_value(&page).expect("row");
                let published = octocode_runtime_base::response::read_share::published_chars(&row);
                if window > 2 * outline.len() {
                    assert!(published.row <= window, "{} > {window}", published.row);
                }
            }
            joined.push_str(page.content.as_deref().expect("content"));
            pages += 1;
            let Some(next) = page.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert!(pages > 1, "window {window}");
        assert_eq!(joined, source, "window {window}");
    }
}

/// Only a whole read that overflows, of a file with an outline smaller than
/// itself, leads with one: a page that holds the file, a read that names its
/// lines, matches, view or page size, plain text and data keep their page.
#[test]
fn other_reads_keep_their_page_without_an_outline() {
    let source = declared(60);
    let whole = fetch_as(
        &source,
        "/fixture/app.ts",
        &plain("/fixture/app.ts"),
        1_000_000,
    );
    assert!(whole.outline.is_none() && whole.next.is_none(), "{whole:?}");
    for fields in [
        json!({"view": "content"}),
        json!({"ranges": [{"startLine": 1}]}),
        json!({"matchString": ["return"]}),
        json!({"limit": 400}),
    ] {
        let mut row = json!({"path": "/fixture/app.ts"});
        row.as_object_mut()
            .expect("row")
            .extend(fields.as_object().expect("fields").clone());
        let q: LocalFetchQuery = serde_json::from_value(row).expect("query");
        let page = fetch_as(&source, "/fixture/app.ts", &q, 3_000);
        assert!(page.outline.is_none(), "{fields}: {page:?}");
    }
    let text = "plain words\n".repeat(2_000);
    let page = fetch_as(
        &text,
        "/fixture/notes.txt",
        &plain("/fixture/notes.txt"),
        3_000,
    );
    assert!(page.outline.is_none() && page.next.is_some(), "{page:?}");
    let data = format!(
        "{{{}}}\n",
        (0..600)
            .map(|i| format!("\n  \"key{i}\": {{\"a\": {i}, \"b\": [1, 2, 3]}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let page = fetch_as(
        &data,
        "/fixture/data.json",
        &plain("/fixture/data.json"),
        3_000,
    );
    assert!(page.outline.is_none() && page.next.is_some(), "{page:?}");
    // An outline no smaller than the file it maps is no overview.
    let consts = filler(1_200);
    let page = fetch_as(&consts, "/fixture/app.ts", &plain("/fixture/app.ts"), 3_000);
    assert!(page.outline.is_none() && page.next.is_some(), "{page:?}");
}

/// Every cut row states what remains in lines: its total (`pagination.total`,
/// or `totalLines` on a first page where it repeats it) less its `offset`
/// and `length` is exactly what the rest of its walk returns, for a whole
/// read and a match read alike.
#[test]
fn every_cut_row_states_the_lines_left() {
    let source = declared(300);
    for fields in [
        json!({}),
        json!({"matchString": ["return a"], "contextLines": {"before": 1, "after": 0}}),
    ] {
        let mut row = json!({"path": "/fixture/app.ts"});
        row.as_object_mut()
            .expect("row")
            .extend(fields.as_object().expect("fields").clone());
        let mut q: LocalFetchQuery = serde_json::from_value(row).expect("query");
        let mut stated = Vec::new();
        loop {
            let page = fetch_as(&source, "/fixture/app.ts", &q, 2_000);
            let wire = serde_json::to_value(&page).expect("row");
            let pagination = &wire["pagination"];
            let total = pagination["total"]
                .as_u64()
                .or_else(|| wire["totalLines"].as_u64())
                .expect("a total");
            let (offset, length) = (
                pagination["offset"].as_u64().expect("offset"),
                pagination["length"].as_u64().expect("length"),
            );
            stated.push((total - offset - length, length));
            let Some(next) = page.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert!(stated.len() > 1, "{fields}");
        for (at, (left, _)) in stated.iter().enumerate() {
            let read_after: u64 = stated[at + 1..].iter().map(|(_, length)| length).sum();
            assert_eq!(*left, read_after, "{fields}: page {at}");
        }
    }
}
