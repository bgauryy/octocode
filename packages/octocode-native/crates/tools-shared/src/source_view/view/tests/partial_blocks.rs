//! A `ranges` read of a pinned remote source that leaves part of a
//! declaration it touches unread names that declaration and those lines,
//! wherever the read sits: from its head, inside it, to its last line,
//! across declarations, or around a nested one. Saved reads
//! (`next.readSpans`, continued work) return exactly those lines and
//! disclose nothing again, so following every read a row offers ends and
//! shows each line once.
use super::*;
use crate::test_support::blocks::{self, Shapes, Span, Walked, lines_of, runs};
use std::collections::BTreeSet;

/// A row window that holds every read here on one page.
const WHOLE: usize = 50_000;

/// Reads one walk takes at most: the first, the remainders it offers, and
/// their pages.
const WALK_READS: usize = 64;

fn read_query(view: &str, ranges: &[Span]) -> LocalFetchQuery {
    let ranges: Vec<_> = ranges
        .iter()
        .map(|&(start, end)| json!({"startLine": start, "endLine": end}))
        .collect();
    query(json!({"view": view, "ranges": ranges}))
}

fn shown(result: &LocalFetchResult) -> BTreeSet<usize> {
    lines_of(result.source_line_ranges.iter().map(|r| (r.start, r.end)))
}

fn block_warnings(result: &LocalFetchResult) -> Vec<&String> {
    result
        .warnings
        .iter()
        .filter(|warning| warning.starts_with("Block "))
        .collect()
}

/// Every read a row offers: its page walk, its saved remainders and a
/// related read.
fn offered(result: &LocalFetchResult) -> Vec<LocalFetchQuery> {
    let Some(next) = &result.next else {
        return vec![];
    };
    next.continue_window
        .iter()
        .chain(&next.read)
        .chain(&next.read_spans)
        .map(|call| call.query.clone())
        .collect()
}

/// Reads `q`, then every read its replies offer, to their end: the first
/// reply and the lines each later read showed.
fn walk(
    text: &str,
    q: &LocalFetchQuery,
    window: usize,
) -> (LocalFetchResult, Vec<BTreeSet<usize>>) {
    let first = fetch_window(text, q, window);
    assert!(first.error.is_none(), "{first:?}");
    let mut pending = offered(&first);
    let mut later = Vec::new();
    while let Some(next) = pending.pop() {
        assert!(later.len() < WALK_READS, "the walk never ends: {next:?}");
        let page = fetch_window(text, &next, window);
        assert!(page.error.is_none(), "{page:?}");
        later.push(shown(&page));
        pending.extend(offered(&page));
    }
    (first, later)
}

/// The declarations the reader recognizes in `text` (name line through last
/// line, several lines each).
fn parsed(text: &str) -> Vec<Span> {
    let document =
        crate::declarations::file_document(text, "/fixture/app.ts").expect("a parsed document");
    let mut spans: Vec<Span> = document
        .declarations
        .iter()
        .map(|d| {
            (
                d.selection_range.start.line as usize + 1,
                d.range.end.line as usize + 1,
            )
        })
        .filter(|&(start, end)| end > start)
        .collect();
    spans.sort_unstable();
    spans
}

/// The 17 retest reads: each names the declarations it leaves partly
/// unread, and following its reads returns their unread lines once, then
/// ends; a read to a declaration's last line, across two declarations or
/// around a nested one too.
#[test]
fn every_rated_read_discloses_the_declarations_it_leaves_partly_unread() {
    let shapes = Shapes::new();
    assert_eq!(
        parsed(&shapes.text),
        shapes.spans(),
        "the fixture parses as written"
    );
    let cases = shapes.cases();
    assert_eq!(cases.len(), 17);
    for case in &cases {
        let (first, later) = walk(&shapes.text, &read_query("content", &case.ranges), WHOLE);
        shapes.check(
            case,
            &Walked {
                first: &shown(&first),
                warnings: &first.warnings,
                later: &later,
            },
        );
    }
}

/// Every range up to a dozen lines over the shapes, and every range over a
/// source of two nesting levels: the walk of each ends, names what it
/// leaves partly unread, and reads each line once.
#[test]
fn following_the_reads_of_any_range_ends_and_reads_each_line_once() {
    let nested = [
        "declare function step(n: number): void;",
        "function outer(): number {",
        "  step(0);",
        "  function inner(): number {",
        "    step(1);",
        "    step(2);",
        "    return 1;",
        "  }",
        "  step(3);",
        "  return inner();",
        "}",
        "class Holder {",
        "  first(): number {",
        "    step(4);",
        "    return 1;",
        "  }",
        "  other(): number {",
        "    step(5);",
        "    return 2;",
        "  }",
        "}",
        "const tail = 0;",
    ]
    .map(|line| format!("{line}\n"))
    .concat();
    let shapes = Shapes::new().text;
    let mut offered_any = 0;
    for (text, longest) in [(nested.as_str(), usize::MAX), (shapes.as_str(), 12)] {
        let total = text.lines().count();
        let declared = parsed(text);
        for start in 1..=total {
            for end in start..=total.min(start.saturating_add(longest)) {
                let (first, later) = walk(text, &read_query("content", &[(start, end)]), WHOLE);
                offered_any += later.len();
                blocks::check_walk(
                    &format!("{start}-{end}"),
                    &declared,
                    &[(start, end)],
                    &Walked {
                        first: &shown(&first),
                        warnings: &first.warnings,
                        later: &later,
                    },
                );
            }
        }
    }
    assert!(
        offered_any > 0,
        "some range leaves a declaration partly unread"
    );
}

/// A remainder is saved work: it carries its read position, so its own
/// reply names nothing again, and it offers no read of a line its first
/// read showed.
#[test]
fn a_remainder_is_continued_work_that_discloses_nothing() {
    let shapes = Shapes::new();
    let process = shapes.span("process");
    let first = fetch_window(
        &shapes.text,
        &read_query("content", &[(process.0 + 15, process.1)]),
        WHOLE,
    );
    let next = first.next.as_ref().expect("a remainder");
    assert!(next.read.is_none(), "no related read: {next:?}");
    let [remainder] = next.read_spans.as_slice() else {
        panic!("one remainder: {:?}", next.read_spans);
    };
    assert!(local_fetch_query::read_progress(&remainder.query).is_some());
    let wire = serde_json::to_value(remainder).expect("call");
    assert_eq!(wire["kind"], "continue", "{wire}");
    let rest = fetch_window(&shapes.text, &remainder.query, WHOLE);
    assert_eq!(
        runs(&shown(&rest)),
        vec![(process.0, process.0 + 14)],
        "the unread head"
    );
    assert!(block_warnings(&rest).is_empty(), "{:?}", rest.warnings);
    assert!(offered(&rest).is_empty(), "{:?}", rest.next);
}

/// A compact read of part of a declaration offers the exact read of the
/// declaration and its selection; a paged read offers only the lines
/// outside its selection, which its own pages read.
#[test]
fn compact_and_paged_reads_inside_a_declaration_offer_what_they_cannot_reach() {
    let shapes = Shapes::new();
    let process = shapes.span("process");
    let named = format!("Block {}-{}.", process.0, process.1);
    let inside = [(process.0 + 4, process.0 + 7)];
    let compact = fetch_window(&shapes.text, &read_query("compact", &inside), WHOLE);
    assert!(
        block_warnings(&compact)
            .iter()
            .any(|warning| warning.starts_with(&named)),
        "{:?}",
        compact.warnings
    );
    let exact: Vec<Span> = compact
        .next
        .as_ref()
        .map(|next| &next.read_spans)
        .into_iter()
        .flatten()
        .flat_map(|read| local_fetch_query::line_ranges(&read.query))
        .map(|range| (range.start, range.end))
        .collect();
    assert_eq!(exact, vec![process], "the exact read of the declaration");

    let wide = [(process.0 + 2, process.1 - 1)];
    let (paged, later) = walk(&shapes.text, &read_query("content", &wide), 120);
    assert!(
        paged.pagination.as_ref().is_some_and(|page| page.has_more),
        "{paged:?}"
    );
    assert!(
        block_warnings(&paged)
            .iter()
            .any(|warning| warning.starts_with(&named)),
        "{:?}",
        paged.warnings
    );
    let outside: Vec<Span> = paged
        .next
        .as_ref()
        .map(|next| &next.read_spans)
        .into_iter()
        .flatten()
        .flat_map(|read| local_fetch_query::line_ranges(&read.query))
        .map(|range| (range.start, range.end))
        .collect();
    assert_eq!(
        outside,
        vec![(process.0, process.0 + 1), (process.1, process.1)],
        "the lines outside the selection"
    );
    let mut seen = shown(&paged);
    for page in &later {
        assert!(seen.is_disjoint(page), "a line read twice");
        seen.extend(page.iter().copied());
    }
    assert_eq!(
        seen,
        lines_of([process]),
        "the pages and the remainder read the declaration once"
    );
}

/// More unread runs than one read's `ranges` hold are offered as several
/// saved reads (`readSpans`, `readSpans2`, …), none over the limit, that
/// together read each unread line once.
#[test]
fn a_remainder_of_many_runs_splits_into_reads_the_contract_holds() {
    use octocode_runtime_base::contracts::query_limits::local_fetch::RANGES_MAX_ITEMS;
    let body = RANGES_MAX_ITEMS * 2 + 4;
    let mut lines = vec!["declare function step(n: number): void;".to_owned()];
    lines.push("function long(): number {".to_owned());
    lines.extend((0..body).map(|step| format!("  step({step});")));
    lines.push("  return 0;".to_owned());
    lines.push("}".to_owned());
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let span = (2, lines.len());
    // Every other body line, so each range leaves a run on both sides.
    let ranges: Vec<Span> = (0..RANGES_MAX_ITEMS)
        .map(|n| (span.0 + 2 + 2 * n, span.0 + 2 + 2 * n))
        .collect();
    let first = fetch_window(&text, &read_query("content", &ranges), WHOLE);
    let reads = &first.next.as_ref().expect("remainders").read_spans;
    assert!(reads.len() > 1, "{reads:?}");
    let mut seen = shown(&first);
    for read in reads {
        assert!(local_fetch_query::line_ranges(&read.query).len() <= RANGES_MAX_ITEMS);
        let rest = fetch_window(&text, &read.query, WHOLE);
        let page = shown(&rest);
        assert!(seen.is_disjoint(&page), "a line read twice");
        seen.extend(page);
        assert!(offered(&rest).is_empty(), "{:?}", rest.next);
    }
    assert_eq!(seen, lines_of([span]), "the declaration, each line once");
}
