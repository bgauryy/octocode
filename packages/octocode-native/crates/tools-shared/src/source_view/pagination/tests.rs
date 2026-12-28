use super::*;
use octocode_contract_types::{LocalFetchQuery, ReadProgressUnit};
use octocode_test_support::json_fixture;

/// A default line page fills its budget as its lines render (`x\n` is three
/// characters of JSON), and the walk resumes to the last line exactly once.
#[test]
fn default_line_pages_fill_the_rendered_budget_and_resume_completely() {
    let source = "x\n".repeat(12_000);
    let mut query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "short.txt"}"#)).expect("query");
    let rendered = octocode_engine::json_size::string_body_units("x\n");
    let first = page_within(
        &source,
        &query,
        LineBudget::bytes(LINE_PAGE_BYTES),
        None,
        None,
        Edges::WHOLE,
        Gaps::ByText,
    );
    assert_eq!(first.pagination.length, LINE_PAGE_BYTES / rendered);
    assert_eq!(first.text, source[..2 * (LINE_PAGE_BYTES / rendered)]);
    let mut walked = first.text.clone();
    let mut page = first;
    while page.pagination.has_more {
        query = continuation(&query, &page.pagination)
            .expect("continuation")
            .continue_window
            .expect("window")
            .query;
        page = page_within(
            &source,
            &query,
            LineBudget::bytes(LINE_PAGE_BYTES),
            None,
            None,
            Edges::WHOLE,
            Gaps::ByText,
        );
        walked.push_str(&page.text);
    }
    assert_eq!(walked, source);
}

/// A line longer than the configured line page but shorter than the
/// default one pages by bytes only through itself: line paging resumes
/// right after it, and the walk reaches every byte exactly once.
#[test]
fn a_line_over_the_configured_page_resumes_line_paging_after_it() {
    let long = format!("{}\n", "y".repeat(3_000));
    let content = format!("{}{long}{}", "short\n".repeat(10), "tail\n".repeat(300));
    let budget = 1_000;
    let mut query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "long.txt"}"#)).expect("query");
    let mut walked = String::new();
    let mut units = Vec::new();
    for _ in 0..20 {
        let page = page_within(
            &content,
            &query,
            LineBudget::bytes(budget),
            None,
            None,
            Edges::WHOLE,
            Gaps::ByText,
        );
        if page.pagination.unit == ReadProgressUnit::Bytes {
            assert!(
                long.contains(&page.text),
                "a byte page stays inside the long line"
            );
        }
        units.push(page.pagination.unit);
        walked.push_str(&page.text);
        let Some(next) = continuation(&query, &page.pagination) else {
            break;
        };
        query = next.continue_window.expect("next").query;
    }
    assert_eq!(walked, content);
    assert_eq!(units.last(), Some(&ReadProgressUnit::Lines), "{units:?}");
}

/// F1: a line within the byte budget that renders over the page's fill (its
/// quotes escape to two characters each) is a line page of its own, and the
/// short lines after it stay line pages: the walk never falls to byte pages
/// for lines a line page holds, and reaches every byte once.
#[test]
fn a_line_rendered_over_the_fill_is_a_one_line_page_and_paging_stays_in_lines() {
    let wide = format!("{}\n", "\"".repeat(150));
    // Past one default byte page, so a byte page it fell to is not the last.
    let content = format!("{wide}{wide}{}", "a\n".repeat(3_000));
    let budget = LineBudget {
        fill: 100,
        line: 200,
        numbers: Numbers::Source,
    };
    assert!(budget.rendered(Gaps::At(&[]), 0, &wide) > budget.fill && wide.len() <= budget.line);
    let mut query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "quotes.txt"}"#)).expect("query");
    let mut walked = String::new();
    let mut units = Vec::new();
    loop {
        let page = page_within(
            &content,
            &query,
            budget,
            None,
            None,
            Edges::WHOLE,
            Gaps::At(&[]),
        );
        units.push(page.pagination.unit);
        walked.push_str(&page.text);
        let Some(next) = continuation(&query, &page.pagination) else {
            break;
        };
        query = next.continue_window.expect("next").query;
    }
    assert_eq!(walked, content);
    assert!(
        units.iter().all(|unit| *unit == ReadProgressUnit::Lines),
        "{units:?}"
    );
}

#[test]
fn default_raw_line_windows_keep_source_coordinates_after_transformations() {
    let source = SourceLines {
        lines: (1..=5_000).filter(|line| line % 2 == 0).collect(),
        total: 5_000,
    };
    let content = "x\n".repeat(source.lines.len());
    let query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "compact.txt"}"#)).expect("query");
    let result = page_within(
        &content,
        &query,
        LineBudget::bytes(LINE_PAGE_BYTES),
        Some(&source),
        None,
        Edges::WHOLE,
        Gaps::ByText,
    );
    assert_eq!(result.text, content);
    assert_eq!(result.pagination.length, source.total);
    assert!(!result.pagination.has_more);
}

/// The whole-line scan: the line holding `offset` measured from its real
/// start to its real end, whatever the page's end.
fn reference(
    content: &str,
    line: usize,
    offset: usize,
    end: usize,
    line_page_bytes: usize,
) -> Option<(usize, usize)> {
    let bytes = content.as_bytes();
    let line_start = bytes[..offset]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1);
    let line_end = bytes[offset..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |at| offset + at + 1);
    (line_end - line_start > line_page_bytes && end >= line_end && line_end < bytes.len())
        .then_some((line_end, line))
}

/// Lines of every length around the line page, read at every offset by
/// pages of several sizes, give the answer of the whole-line scan.
#[test]
fn a_bounded_scan_answers_as_the_whole_line_scan() {
    let page = 8;
    let content: String = [0, 1, 7, 8, 9, 10, 20, 3, 8, 9, 0]
        .iter()
        .map(|len| format!("{}\n", "x".repeat(*len)))
        .collect::<String>()
        + "tail without newline";
    let mut oversized = 0;
    for offset in 0..=content.len() {
        let line = 1 + content.as_bytes()[..offset]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
        for length in [1, 4, 8, 9, 16, 30, content.len()] {
            let end = (offset + length).min(content.len());
            let expected = reference(&content, line, offset, end, page);
            oversized += usize::from(expected.is_some());
            assert_eq!(
                oversized_line_end(&content, line, offset, end, page, Edges::WHOLE),
                expected,
                "offset {offset} end {end}"
            );
        }
    }
    assert!(oversized > 20, "the corpus reaches oversized lines");
}

/// A walk of a transformed view (raw lines behind each view line, some
/// dropped) through an oversized view line: every `next` moves forward, no
/// query repeats, and the pages join to the view. A byte page that ends the
/// long line resumes at the raw line after it, not at its view index (the
/// compact `auth.css` walk cycled lines -> bytes -> bytes -> lines -> lines).
#[test]
fn a_transformed_view_walks_through_an_oversized_line_without_repeating() {
    for (before, long_bytes, after, dropped_every) in [
        (23, 17_765, 76, 3),
        (1, 40_000, 2, 2),
        (5, 16_385, 0, 4),
        (0, 33_000, 9, 5),
    ] {
        let raw_total = (before + 1 + after) * dropped_every;
        let lines: Vec<usize> = (1..=raw_total)
            .filter(|line| line % dropped_every == 0)
            .collect();
        let source = SourceLines {
            lines,
            total: raw_total,
        };
        let mut content = String::new();
        for index in 0..before + 1 + after {
            if index == before {
                content.push_str(&"b".repeat(long_bytes));
                content.push('\n');
            } else {
                content.push_str(&format!("line {index}\n"));
            }
        }
        let mut query: LocalFetchQuery =
            serde_json::from_value(json_fixture(r#"{"path": "auth.css"}"#)).expect("query");
        let mut walked = String::new();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let page = page_within(
                &content,
                &query,
                LineBudget::bytes(LINE_PAGE_BYTES),
                Some(&source),
                None,
                Edges::WHOLE,
                Gaps::ByText,
            );
            walked.push_str(&page.text);
            let Some(next) = continuation(&query, &page.pagination) else {
                break;
            };
            query = next.continue_window.expect("next").query;
            let key = serde_json::to_string(&query).expect("key");
            assert!(
                seen.insert(key.clone()),
                "repeated {key} at {before}/{long_bytes}"
            );
        }
        assert_eq!(walked, content, "{before}/{long_bytes}/{after}");
    }
}

/// The pages of the walk of `content` from its first, each as the view
/// bytes it shows (a page of several windows: one span per window), with
/// the spans the page flagged `rest_of_line` showed.
fn walk_spans(
    content: &str,
    windows: &[(usize, usize)],
) -> (Vec<(usize, usize)>, Vec<usize>, Option<usize>) {
    let long_lines = Some(LongLines {
        match_windows: windows,
    });
    let budget = LineBudget::bytes(LINE_PAGE_BYTES);
    let mut query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "bundle.min.js"}"#)).expect("query");
    let (mut pages, mut shown, mut rest) = (Vec::new(), Vec::new(), None);
    loop {
        let page = page_within(
            content,
            &query,
            budget,
            None,
            long_lines,
            Edges::WHOLE,
            Gaps::ByText,
        );
        let at = match page.pagination.unit {
            ReadProgressUnit::Bytes => page.pagination.offset,
            ReadProgressUnit::Lines => content
                .split_inclusive('\n')
                .take(page.pagination.offset)
                .map(str::len)
                .sum(),
        };
        let pieces = placed_pieces(at, &page.text);
        for &(at, piece) in &pieces {
            assert_eq!(&content[at..at + piece.len()], piece);
        }
        if page.rest_of_line {
            assert_eq!(rest.replace(shown.len()), None, "one page ends the line");
        }
        shown.push(pieces.len());
        pages.extend(pieces.iter().map(|&(at, piece)| (at, at + piece.len())));
        assert!(pages.len() < 50, "the walk ends");
        let Some(next) = continuation(&query, &page.pagination) else {
            assert!(!page.pagination.has_more);
            break;
        };
        query = next.continue_window.expect("window").query;
    }
    (pages, shown, rest)
}

/// The byte walk of a line with match windows that one page holds: after
/// the line page before it, one page shows every window in source order
/// (near windows joined into one run, far ones behind a marker naming the
/// bytes between) and says the rest of the line is its optional read
/// (`rest_of_line`); line paging resumes right after, so the lines that
/// follow (the next matches) are the next page, not behind the line's
/// unmatched bytes. No byte is on two pages.
#[test]
fn a_match_first_walk_shows_every_window_then_the_next_lines() {
    let line = "ab".repeat(20_000);
    let content = format!("head\n{line}\ntail\n");
    let start = "head\n".len();
    let end = start + line.len() + 1;
    let near = octocode_runtime_base::response::page_windows::ROW_SKELETON_CHARS - 1;
    let windows = [
        (start, start + 100),
        (start + 10_000, start + 10_200),
        // Nearer than a row's skeleton: one run with the window before.
        (start + 10_200 + near, start + 10_300 + near),
        (end - 51, end),
    ];
    let runs = [windows[0], (windows[1].0, windows[2].1), windows[3]];
    let (pages, shown, rest) = walk_spans(&content, &windows);
    assert_eq!(rest, Some(1), "the windows page ends the line's walk");
    assert_eq!(shown, [1, 3, 1], "every run of windows on one page");
    assert_eq!(pages[0], (0, start), "the short line before, by lines");
    assert_eq!(&pages[1..4], &runs, "in order");
    assert_eq!(&pages[4..], &[(end, content.len())], "then the tail");
}

/// The byte walk of a line whose match windows one page does not hold:
/// every window once, in source order, over as many pages as they take; the
/// page that shows the last one says the rest of the line is its optional
/// read (`rest_of_line`), and line paging resumes right after. The line's
/// unmatched bytes are no page of the read (a minified `bootstrap.min.js`
/// read walked 36 pages of them after its 4 pages of hits), and no byte is
/// on two pages.
#[test]
fn a_match_first_walk_of_windows_over_a_page_ends_at_its_last_window() {
    let line = "ab".repeat(20_000);
    let content = format!("head\n{line}\ntail\n");
    let start = "head\n".len();
    let end = start + line.len() + 1;
    // Three runs of windows, more than one page together.
    let wide = LINE_PAGE_BYTES / 2;
    let runs = [
        (start, start + wide),
        (start + 15_000, start + 15_000 + wide),
        (end - wide - 100, end - 100),
    ];
    let (pages, shown, rest) = walk_spans(&content, &runs);
    assert_eq!(pages[0], (0, start), "the short line before, by lines");
    assert_eq!(&pages[1..4], &runs, "the windows, in order");
    let last_window = shown.len() - 2;
    assert_eq!(
        rest,
        Some(last_window),
        "the last window's page ends the line"
    );
    assert_eq!(&pages[4..], &[(end, content.len())], "then the tail");
}

/// A line one byte page holds whole is not reordered, whatever windows it
/// has; a line page before a long line without windows fills up with that
/// line's first bytes, and without the long-line policy it does not.
#[test]
fn only_a_line_longer_than_a_byte_page_is_walked_match_first_or_filled() {
    let query: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path": "a.txt"}"#)).expect("query");
    let budget = LineBudget::bytes(LINE_PAGE_BYTES);
    let short = format!("head\n{}\n", "x".repeat(3_000));
    let windows = [(2_000, 2_100)];
    let page = page_within(
        &short,
        &query,
        budget,
        None,
        Some(LongLines {
            match_windows: &windows,
        }),
        Edges::WHOLE,
        Gaps::ByText,
    );
    assert_eq!(page.text, short);
    assert_eq!(page.pagination.unit, ReadProgressUnit::Lines);

    let long = format!("head\n{}\n", "x".repeat(40_000));
    let filled = page_within(
        &long,
        &query,
        budget,
        None,
        Some(LongLines { match_windows: &[] }),
        Edges::WHOLE,
        Gaps::ByText,
    );
    assert_eq!(filled.pagination.unit, ReadProgressUnit::Bytes);
    assert_eq!(filled.pagination.offset, 0);
    assert_eq!(
        filled.text.len() + 1,
        LINE_PAGE_BYTES,
        "full: `\\n` takes two"
    );
    assert_eq!(filled.view_lines, (1, 2));
    let plain = page_within(
        &long,
        &query,
        budget,
        None,
        None,
        Edges::WHOLE,
        Gaps::ByText,
    );
    assert_eq!(plain.text, "head\n");
    assert_eq!(plain.pagination.unit, ReadProgressUnit::Lines);
}

#[test]
fn compact_pages_resume_after_a_byte_window_with_earlier_gaps() {
    use crate::source_view::extraction::OMISSION_LINE;
    let view = format!(
        "1:one\n--\n4:{}\n5:five\n6:six\n",
        "🦀".repeat(LINE_PAGE_BYTES)
    );
    let selected = [1, OMISSION_LINE, 4, 5, 6];
    let source = SourceLines::of_selected_gutter(&view, &selected).expect("ordered selection");
    let mut q: LocalFetchQuery =
        serde_json::from_value(json_fixture(r#"{"path":"code.ts"}"#)).expect("query");
    let mut text = String::new();
    let mut seen = std::collections::HashSet::new();
    loop {
        assert!(
            seen.insert(serde_json::to_string(&q).expect("query")),
            "repeated page"
        );
        let page = page_within(
            &view,
            &q,
            LineBudget::bytes(LINE_PAGE_BYTES),
            Some(&source),
            None,
            Edges::WHOLE,
            Gaps::ByText,
        );
        text.push_str(&page.text);
        let Some(next) = continuation(&q, &page.pagination) else {
            break;
        };
        q = next.continue_window.expect("read progress").query;
    }
    assert!(
        text.lines()
            .filter(|line| *line != "--")
            .eq(view.lines().filter(|line| *line != "--")),
        "byte paging lost or repeated selected text"
    );
    assert_eq!(
        source.total,
        selected.iter().filter(|&&n| n != OMISSION_LINE).count()
    );
}
