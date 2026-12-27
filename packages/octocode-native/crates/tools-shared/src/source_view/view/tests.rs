mod auto_view;
mod hidden;
use super::*;
use crate::source_view::types::HITS_RANGES_PER_READ;
use octocode_contract_types::{ErrorCode, LocalFetchQuery};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use octocode_test_support::json_fixture;
use serde_json::json;
use std::path::Path;

fn query(fields: serde_json::Value) -> LocalFetchQuery {
    let mut row = json_fixture(r#"{"path": "/fixture/app.ts"}"#);
    row.as_object_mut()
        .expect("query")
        .extend(fields.as_object().expect("fields").clone());
    serde_json::from_value(row).expect("canonical reader query")
}

fn fetch_window(source: &str, q: &LocalFetchQuery, window: usize) -> LocalFetchResult {
    process_fetched_content(
        q,
        source.as_bytes(),
        Path::new("/fixture/app.ts"),
        &SourceFacts {
            window: Some(window),
            ..SourceFacts::default()
        },
        &ContentSecurity::new(),
        &NeverCancel,
    )
}

fn filler(n: usize) -> String {
    (1..=n)
        .map(|i| format!("const filler_{i} = {i};\n"))
        .collect()
}

fn walk(source: &str, mut q: LocalFetchQuery, window: usize) -> (String, usize) {
    let mut joined = String::new();
    let mut pages = 0;
    loop {
        let result = fetch_window(source, &q, window);
        assert!(result.error.is_none(), "{result:?}");
        joined.push_str(result.content.as_deref().expect("content"));
        pages += 1;
        assert!(pages < source.len() + 2, "progress must terminate");
        let Some(next) = result.next.and_then(|next| next.continue_window) else {
            break;
        };
        assert_ne!(next.query, q, "continuation must advance");
        if local_fetch_query::unit(&next.query) == local_fetch_query::unit(&q) {
            assert!(
                local_fetch_query::offset(&next.query).unwrap_or(0)
                    > local_fetch_query::offset(&q).unwrap_or(0)
            );
        }
        q = next.query;
    }
    (joined, pages)
}

#[test]
fn default_read_and_explicit_ranges_reconstruct_complete_source() {
    let source = filler(1_200);
    for fields in [
        json!({}),
        json_fixture(r#"{"ranges": [{"startLine": 1, "endLine": 1200}]}"#),
    ] {
        let (actual, pages) = walk(&source, query(fields), 1200);
        assert_eq!(actual, source);
        assert!(pages > 1);
    }
}

#[test]
fn an_unanchored_read_uses_the_response_budget_and_small_files_finish() {
    let source = filler(1_200);
    let first = fetch_window(&source, &query(json!({})), 50_000);
    assert_eq!(first.content.as_deref(), Some(source.as_str()));
    assert!(first.next.is_none());
    assert_eq!(first.returned_lines, Some(1200));
    let small = filler(10);
    let out = fetch_window(&small, &query(json!({})), 1200);
    assert_eq!(out.content.as_deref(), Some(small.as_str()));
    assert!(out.next.is_none());
}

/// A misremembered declaration head is served as the file's one
/// declaration of its name, and the warning names only the name that line
/// declares: a pattern that is no head is not called a declaration.
#[test]
fn a_misremembered_head_names_only_the_declared_name_it_served() {
    let source = "export function parseEnv(text: string) {\n  return text;\n}\nparseEnv('x');\n";
    let read = fetch_window(
        source,
        &query(json!({"matchString": ["const parseEnv(", "parseEnv(zz"]})),
        50_000,
    );
    assert_eq!(
        read.warnings.first().map(String::as_str),
        Some(
            "No line holds `const parseEnv(`, `parseEnv(zz`: served the declaration of `parseEnv` at line 1 instead."
        ),
        "{read:?}"
    );
}

/// The name of a misremembered head counts whole identifiers only: `emitt`
/// inside `EventEmitter` is another name, so the hint counts, and its read
/// selects, only the line that uses `emitt` itself.
#[test]
fn a_misremembered_heads_name_counts_whole_identifiers_only() {
    let source = "use(emitt);\nuse(EventEmitter);\n";
    let read = fetch_window(
        source,
        &query(json!({"matchString": ["function emitt("]})),
        50_000,
    );
    assert_eq!(
        read.hints,
        ["No line holds it as written; 1 line matches `emitt`: the related[] call reads them."],
        "{read:?}"
    );
    let named = read
        .next
        .as_ref()
        .and_then(|next| next.read.as_ref())
        .expect("the name's read");
    let served = fetch_window(source, &named.query, 50_000);
    let text = served.content.as_deref().unwrap_or_default();
    assert!(
        served.selected_match_count == Some(1)
            && text.contains("use(emitt);")
            && !text.contains("EventEmitter"),
        "{served:?}"
    );
    // A name the file holds only inside longer identifiers offers no read of it.
    let inside = fetch_window(
        "use(EventEmitter);\n",
        &query(json!({"matchString": ["function emitt("]})),
        50_000,
    );
    assert!(
        inside.hints.iter().all(|hint| !hint.contains("`emitt`")),
        "{inside:?}"
    );
}

/// `warnings` carry coverage, and a compact read served as requested covers
/// its selection whole: no page of it, the first or a later one, in one page
/// or many, states a warning. What compaction kept of the source is no
/// evidence; a compact view no smaller than the content view is served as
/// the content view, and `viewFallback` says so.
#[test]
fn a_compact_read_served_whole_states_no_warning_on_any_page() {
    let source = format!("{}// a note\n{}", filler(60), filler(60)).replace("const", "    const");
    for window in [500, 50_000] {
        let mut q = query(json!({"view": "compact"}));
        let mut pages = 0;
        loop {
            let result = fetch_window(&source, &q, window);
            assert_eq!(result.view, Some(ReadView::Compact), "{result:?}");
            assert!(
                result.warnings.is_empty(),
                "window {window} page {pages}: {:?}",
                result.warnings
            );
            pages += 1;
            let Some(next) = result.next.and_then(|next| next.continue_window) else {
                break;
            };
            q = next.query;
        }
        assert_eq!(pages > 1, window == 500, "window {window}: {pages} pages");
    }
}

mod fit;
mod hit_index;
mod overview;
mod pages;
mod partial_blocks;
mod published_units;
mod scan_memo;
mod scan_refusal;

/// A source whose every line ends in `\r\n` marks each raw line page for
/// numbering without the `\r` and states the line ending on its first page
/// only; a source with one bare `\n` keeps every byte and states nothing.
#[test]
fn a_crlf_source_marks_its_line_pages_and_states_the_ending_once() {
    let crlf: String = (1..=40).map(|i| format!("const v{i} = {i};\r\n")).collect();
    let q = query(json!({}));
    let first = fetch_window(&crlf, &q, 200);
    assert!(first.crlf, "{first:?}");
    let note = |result: &LocalFetchResult| {
        result
            .warnings
            .iter()
            .filter(|warning| warning.contains("CRLF"))
            .count()
    };
    assert_eq!(note(&first), 1, "{:?}", first.warnings);
    let wire = serde_json::to_value(&first).expect("row");
    assert_eq!(
        wire[octocode_runtime_base::response::numbered::CRLF],
        json!(true)
    );
    let next = first
        .next
        .as_ref()
        .and_then(|next| next.continue_window.clone())
        .expect("a second page");
    let second = fetch_window(&crlf, &next.query, 200);
    assert!(second.crlf && note(&second) == 0, "{:?}", second.warnings);
    let mixed = format!("{crlf}tail\n");
    let plain = fetch_window(&mixed, &q, 200);
    assert!(!plain.crlf && note(&plain) == 0, "{:?}", plain.warnings);
}

/// When the optional calls fit, a paged `[hits]` index leads to one
/// `ranges` read of exactly those spans (`next.readSpans`), and that read
/// returns each span's lines and no other.
#[test]
fn a_hits_index_leads_to_a_ranges_read_of_its_declarations() {
    let function = |name: &str| {
        format!(
            "function {name}() {{\n  let a = 1;\n  let b = 2;\n  let c = 3;\n  return needle; // {}\n  let d = 4;\n  let e = 5;\n}}\n",
            "source evidence ".repeat(12)
        )
    };
    let source: String = (0..12)
        .map(|i| format!("{}{}", filler(5), function(&format!("fn_{i}"))))
        .collect();
    let q = query(json!({"matchString": ["needle"], "contextLines": {"before": 3, "after": 3}}));
    let result = fetch_window(&source, &q, 3_000);
    assert!(fits_share(&result, Some(3_000)));
    let index = result.outline.as_deref().expect("hits index");
    assert!(index.starts_with(HITS_MARKER), "{index}");
    assert!(
        result.pagination.as_ref().is_some_and(|page| page.has_more),
        "{:?} {}",
        result.pagination,
        result.content.as_deref().map_or(0, str::len)
    );
    let lead = result
        .next
        .and_then(|next| next.read_spans.into_iter().next())
        .expect("readSpans lead");
    assert!(local_fetch_query::has_ranges(&lead.query));
    assert!(!local_fetch_query::has_matches(&lead.query));
    let read = fetch_window(&source, &lead.query, 100_000);
    assert!(read.error.is_none(), "{read:?}");
    let body = read.content.expect("content");
    assert!(
        body.contains("function fn_0") && body.contains("function fn_11"),
        "{body}"
    );
    assert!(!body.contains("filler_1 "), "{body}");
}

/// A dense index can fit while the same spans repeated as executable
/// ranges would crowd the actual matches off the first page.
#[test]
fn match_string_keeps_its_index_and_pages_the_source_within_the_default_window() {
    let window = octocode_runtime_base::id::DEFAULT_RESPONSE_CHARS;
    let source: String = (0..HITS_RANGES_PER_READ)
        .map(|i| {
            format!(
                "function fn{i}() {{\n  return needle; // {}\n}}\n\n",
                "source evidence ".repeat(12)
            )
        })
        .collect();
    let q = query(json!({"matchString": ["needle"]}));
    let first = fetch_window(&source, &q, window);
    let index = first.outline.as_deref().expect("hit index");
    assert_eq!(index.lines().skip(1).count(), HITS_RANGES_PER_READ);
    assert!(fits_share(&first, Some(window)));
    assert!(
        first
            .next
            .as_ref()
            .expect("source cursor")
            .read_spans
            .is_empty()
    );
    // When the index takes its full allowance, the row still pays for
    // the cursor, line numbers and metadata alongside the hit lines.
    let tight = 2 * octocode_engine::json_size::string_body_units(index);
    let at_limit = fetch_window(&source, &q, tight);
    assert_eq!(at_limit.outline, first.outline);
    assert!(fits_share(&at_limit, Some(tight)));
    let (joined, pages) = walk(&source, q, window);
    assert!(pages > 1);
    assert_eq!(
        joined.matches("return needle;").count(),
        HITS_RANGES_PER_READ
    );
}

/// The hit index names every declaration. A related read should request
/// each line just once, even across nested declarations and chunk boundaries.
#[test]
fn match_string_groups_overlapping_spans_before_chunking() {
    let end = HITS_RANGES_PER_READ * 2 + 2;
    let mut runs = vec![(Some((1, end, "outer")), vec![1])];
    runs.extend(
        (1..end)
            .step_by(2)
            .map(|n| (Some((n, n + 1, "inner")), vec![n])),
    );
    runs.push((Some((end + 1, end + 2, "adjacent")), vec![end + 1]));
    runs.push((Some((end + 5, end + 8, "separate")), vec![end + 5]));
    let q = query(json!({"matchString":["needle"]}));
    let reads = read_spans::read_spans(&q, &runs);
    assert_eq!(reads.len(), 1);
    assert_eq!(
        local_fetch_query::line_ranges(&reads[0]),
        [
            LineRange {
                start: 1,
                end: end + 2
            },
            LineRange {
                start: end + 5,
                end: end + 8
            }
        ]
    );
}

/// An index of more spans than one `ranges` read holds leads to numbered
/// reads (`readSpans`, `readSpans2`, …) that together cover each span once.
#[test]
fn hits_leads_chunk_the_spans_and_cover_each_once() {
    let count = HITS_RANGES_PER_READ * 2 + 50;
    let source: String = (0..count)
        .map(|i| {
            format!(
                "function fn_{i}() {{\n  let a = 1;\n  let b = 2;\n  let c = 3;\n  return needle; // {}\n  let d = 4;\n  let e = 5;\n}}\n\n", "source evidence ".repeat(12)
            )
        })
        .collect();
    let q = query(json!({"matchString": ["needle"], "contextLines": {"before": 3, "after": 3}}));
    let result = fetch_window(&source, &q, 48_000);
    assert!(fits_share(&result, Some(48_000)));
    let index = result.outline.as_deref().expect("hits index");
    let rows = index
        .lines()
        .skip(1)
        .filter(|row| row.contains(':'))
        .count();
    assert_eq!(rows, count, "the index lists every span");
    let next = result.next.expect("leads");
    assert_eq!(
        next.read_spans.len(),
        count.div_ceil(HITS_RANGES_PER_READ),
        "one read per full chunk of spans, plus the remainder"
    );
    let wire = serde_json::to_value(&next).expect("serializes");
    for n in 1..=next.read_spans.len() {
        let name = if n == 1 {
            "readSpans".to_owned()
        } else {
            format!("readSpans{n}")
        };
        assert!(wire.get(&name).is_some(), "{name} in {wire}");
    }
    let mut starts: Vec<usize> = next
        .read_spans
        .iter()
        .flat_map(|read| local_fetch_query::line_ranges(&read.query))
        .map(|range| range.start)
        .collect();
    assert!(
        next.read_spans
            .iter()
            .all(|read| local_fetch_query::line_ranges(&read.query).len() <= HITS_RANGES_PER_READ)
    );
    starts.sort_unstable();
    starts.dedup();
    assert_eq!(starts.len(), count, "every span once");
}
