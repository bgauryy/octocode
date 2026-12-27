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

/// The rows of outline `rows` page 1 (`text`, from line 1) does not show
/// whole: a row whose span (`A-B:`, or an import run's `(lines A-B)`) ends
/// after page 1's last complete line; every row when none would stay.
fn past_page(rows: &str, text: &str) -> String {
    let shown = text.matches('\n').count() as u64;
    let end = |row: &str| {
        let (start, end, body) =
            octocode_runtime_base::response::numbered::span_row(row).expect("an outline row");
        let run = body
            .strip_suffix(')')
            .and_then(|body| body.rsplit_once(" (lines "))
            .and_then(|(_, span)| span.split_once('-'))
            .and_then(|(_, last)| last.parse().ok());
        end.or(run).unwrap_or(start)
    };
    let past = rows
        .lines()
        .filter(|row| end(row) > shown)
        .collect::<Vec<_>>();
    assert!(
        past.len() < rows.lines().count(),
        "page 1 shows a declaration whole: {text}"
    );
    if past.is_empty() {
        rows.to_owned()
    } else {
        past.join("\n")
    }
}

/// `count` functions of `body` lines each: a source whose outline is a
/// few rows of a long text.
fn long_bodies(count: usize, body: usize) -> String {
    let mut source = String::new();
    for i in 0..count {
        source.push_str(&format!("function g{i}(value: number) {{\n"));
        for line in 0..body {
            source.push_str(&format!("  const v{line} = value * {line} + {i};\n"));
        }
        source.push_str("}\n");
    }
    source
}

/// A class of `members` one-line methods: an outline of one top-level
/// declaration holding every method.
fn one_class(members: usize) -> String {
    let mut source = String::from("export class Big {\n");
    for i in 0..members {
        source.push_str(&format!(
            "  m{i}(value: number) {{ return value + {i}; }}\n"
        ));
    }
    source.push_str("}\n");
    source
}

/// The lead of a whole read is bounded by its first page: the whole outline
/// when it takes at most half the page, else the top-level declarations
/// with their member counts, else none and a needed `view:"symbols"` read
/// (a 300,000-line file served about 360 pages of outline before line 1).
/// Page 1 always carries line 1, and the walk reads every line once.
#[test]
fn a_whole_read_leads_within_its_first_page_and_page_one_holds_line_one() {
    for (source, lines, window, lead) in [
        (long_bodies(5, 18), 100, 2_000, Some(OUTLINE_MARKER)),
        (one_class(9_998), 10_000, 8_000, Some(TOP_LEVEL_MARKER)),
        (declared(2_000), 10_000, 8_000, None),
        (declared(60_000), 300_000, 8_000, None),
    ] {
        let room = octocode_runtime_base::response::page_windows::row_window(Some(window)) / 2;
        assert!(source.lines().count() >= lines - 2, "{lines}");
        let first = fetch_as(
            &source,
            "/fixture/app.ts",
            &plain("/fixture/app.ts"),
            window,
        );
        let text = first.content.as_deref().expect("content");
        assert!(
            !text.is_empty() && source.starts_with(text),
            "{lines}: page 1 is the file's head"
        );
        let marker = first.outline.as_deref().map(|outline| {
            assert!(
                octocode_engine::json_size::string_body_units(outline) <= room,
                "{lines}: the lead takes at most half the page"
            );
            outline.lines().next().expect("a marker")
        });
        assert_eq!(marker, lead, "{lines}");
        let symbols = first
            .next
            .as_ref()
            .and_then(|next| next.read.as_ref())
            .map(|read| local_fetch_query::view(&read.query));
        match lead {
            Some(OUTLINE_MARKER) => assert_eq!(
                first
                    .outline
                    .as_deref()
                    .and_then(|outline| outline.split_once('\n'))
                    .map(|(_, rows)| rows),
                Some(past_page(&symbols_of(&source, "/fixture/app.ts"), text).as_str()),
                "the outline is the symbols view's, less what page 1 shows whole"
            ),
            // A file past the parse budget has no outline to offer.
            _ if lines > 10_000 => {}
            _ => assert_eq!(
                symbols,
                Some(ReadView::Symbols),
                "{lines}: the symbols read is offered"
            ),
        }
        if lines > 10_000 {
            continue;
        }
        let mut q = plain("/fixture/app.ts");
        let mut joined = String::new();
        let mut pages = 0;
        loop {
            let page = fetch_as(&source, "/fixture/app.ts", &q, window);
            assert!(page.error.is_none(), "{page:?}");
            assert!(pages == 0 || page.outline.is_none(), "only page 1 leads");
            joined.push_str(page.content.as_deref().expect("content"));
            pages += 1;
            let Some(next) = page.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert_eq!(joined, source, "{lines}: every line once");
    }
}

/// A walk builds its lead's outline once, on its first page: a cursor page
/// reads on from its lines and builds nothing.
#[test]
fn a_walk_builds_its_outline_once() {
    let source = declared(400);
    super::super::OUTLINE_BUILDS.with(|builds| builds.set(0));
    let mut q = plain("/fixture/app.ts");
    let mut pages = 0;
    loop {
        let page = fetch_as(&source, "/fixture/app.ts", &q, 8_000);
        pages += 1;
        let Some(next) = page.next.and_then(|next| next.continue_window) else {
            break;
        };
        q = next.query;
    }
    assert!(pages > 3, "{pages} pages");
    assert_eq!(super::super::OUTLINE_BUILDS.with(std::cell::Cell::get), 1);
}

/// Only a whole read that overflows, of a file with an outline smaller than
/// itself, leads with a file outline: a page that holds the file, a read that
/// names its lines, view or page size, an unenclosed match read, plain text
/// and data lead with nothing, and an enclosed match read leads only with
/// `[hits]`.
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
        json!({"matchString": ["header"]}),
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
    let matched: LocalFetchQuery =
        serde_json::from_value(json!({"path": "/fixture/app.ts", "matchString": ["return"]}))
            .expect("query");
    let matched_page = fetch_as(&source, "/fixture/app.ts", &matched, 3_000);
    assert_eq!(
        matched_page
            .outline
            .as_deref()
            .and_then(|lead| lead.lines().next()),
        Some(HITS_MARKER),
        "{matched_page:?}"
    );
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

/// A whole-file read that states `auto` (the smart default of
/// ghGetFileContent) leads exactly as one that leaves its view out, and its
/// continuation pages never lead.
#[test]
fn a_whole_auto_read_keeps_the_outline_lead_of_a_plain_read() {
    let auto: LocalFetchQuery =
        serde_json::from_value(json!({"path": "/fixture/app.ts", "view": "auto"})).expect("query");
    for (source, window) in [(long_bodies(5, 18), 1_400), (one_class(9_998), 8_000)] {
        let lead_of = |q: &LocalFetchQuery| {
            fetch_as(&source, "/fixture/app.ts", q, window)
                .outline
                .map(|outline| outline.lines().next().unwrap_or_default().to_owned())
        };
        let expected = lead_of(&plain("/fixture/app.ts"));
        assert!(expected.is_some(), "the plain read leads");
        assert_eq!(lead_of(&auto), expected);
        let mut q = auto.clone();
        let mut pages = 0;
        loop {
            let page = fetch_as(&source, "/fixture/app.ts", &q, window);
            assert!(pages == 0 || page.outline.is_none(), "only page 1 leads");
            pages += 1;
            let Some(next) = page.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert!(pages > 1);
    }
}
