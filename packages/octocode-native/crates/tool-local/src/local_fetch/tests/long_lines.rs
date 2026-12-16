//! One very long line (a minified bundle, a one-line JSON dump) stays
//! reachable in full through `next.*`, in pages of a sensible size.
use super::*;
use octocode_contract_types::ReadProgressUnit;
use octocode_test_support::json_fixture;

/// A source of `len` bytes whose every 9-byte record is its own position, so
/// a page read from the wrong place cannot equal the source's slice.
fn positional(len: usize) -> String {
    (0..len.div_ceil(9))
        .map(|at| format!("{at:08};"))
        .collect::<String>()[..len]
        .to_owned()
}

/// A byte page of a long line fits the response window the caller set: at
/// `responseChars` 500 no page holds more than that window's page budget,
/// and the pages still join to the line, each byte once.
#[test]
fn a_byte_page_never_exceeds_the_callers_response_page() {
    let fixture = Fixture::new();
    let source = positional(20_000);
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    let room = octocode_runtime_base::response::page_windows::page_budget(Some(500));
    let mut query = q(&path);
    let mut collected = String::new();
    let mut pages = 0;
    loop {
        let read = execute_local_fetch(&query, &paths, &Safe, &NeverCancel, Some(500), false);
        assert_eq!(read.status, ReadStatus::Success, "{read:?}");
        let page = read.pagination.as_ref().expect("pagination");
        assert_eq!(page.unit, ReadProgressUnit::Bytes, "{page:?}");
        assert_eq!(page.offset, collected.len(), "pages are contiguous");
        let text = read.content.as_deref().expect("content");
        assert!(
            octocode_runtime_base::response::cut::escaped_len(text) <= room,
            "a page of {} chars under a {room}-char room",
            octocode_runtime_base::response::cut::escaped_len(text)
        );
        collected.push_str(text);
        pages += 1;
        let Some(next) = read.next.and_then(|next| next.continue_window) else {
            break;
        };
        query = next.query;
        assert!(pages < 1_000, "the walk ends");
    }
    assert_eq!(collected, source);
}

#[test]
fn narrow_mixed_line_pages_fit_the_read_window_and_rebuild_the_source() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let window = 500;
    for word in ["plain ", "漢🙂", "\"\t"] {
        let source = format!(
            "one\n{}\nlast\n",
            word.repeat(
                octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE / word.len() + 1
            )
        );
        let path = fixture.write("mixed.txt", &source);
        for (_, text) in walk_exactly_once(&q(&path), &paths, Some(window), &source) {
            assert!(
                octocode_runtime_base::response::cut::escaped_len(&text) <= window,
                "splittable text alone exceeds the requested {window} characters"
            );
        }
    }
}

/// The related localFetch reads `next` names (kind `related`) as JSON rows.
fn related_rows(read: &LocalFetchResult) -> Vec<serde_json::Value> {
    let next = serde_json::to_value(&read.next).expect("next serializes");
    next.as_object()
        .into_iter()
        .flat_map(|calls| calls.values())
        .filter(|call| call["kind"] == "related" && call["tool"] == "localFetch")
        .map(|call| call["input"]["queries"][0].clone())
        .collect()
}

/// The most bytes a first answer about a match in a long line takes.
const WINDOW_PAGE_BYTES: usize = 400;

/// D3, Q4: a match deep inside a line too long for one page is on page 1,
/// with the bytes around it, at the byte offset the page states. Page 1
/// holds every match of the read's last line, so no page follows it: the
/// rest of the line is an optional read of the whole line (`related`),
/// whose own walk is the line, redacted prefix and suffix, every byte
/// exactly once.
#[test]
fn a_match_deep_in_a_long_line_is_on_page_one_and_the_line_is_an_optional_read() {
    let fixture = Fixture::new();
    let filler = positional(300_000);
    let hit_at = 200_000;
    let line = format!(
        "{}SECRET{}NEEDLE_HIT{}SECRET{}",
        &filler[..50_000],
        &filler[50_000..hit_at],
        &filler[hit_at..250_000],
        &filler[250_000..]
    );
    let path = fixture.write("bundle.min.js", format!("{line}\n"));
    let paths = Paths(fixture.0.clone());
    let view = format!("{line}\n").replace("SECRET", "[REDACTED]");
    let query = qj(&path, json_fixture(r#"{"matchString": ["NEEDLE_HIT"]}"#));

    let read = fetch(&query, &paths);
    assert_eq!(read.status, ReadStatus::Success, "{read:?}");
    let page = read.pagination.clone().expect("pagination");
    assert_eq!(page.unit, ReadProgressUnit::Bytes, "{page:?}");
    let text = read.content.as_deref().expect("content");
    let hit = view.find("NEEDLE_HIT").expect("hit");
    assert!(
        text.contains("NEEDLE_HIT"),
        "page 1 holds the match: {text}"
    );
    assert!(text.len() <= WINDOW_PAGE_BYTES, "{} bytes", text.len());
    assert!(
        page.offset < hit && hit + "NEEDLE_HIT".len() < page.offset + page.length,
        "the page states where its bytes are, around byte {hit}: {page:?}"
    );
    assert_eq!(page.total_bytes, view.len(), "{page:?}");
    assert!(!page.has_more, "no page follows: {page:?}");
    assert!(
        read.next
            .as_ref()
            .is_none_or(|next| next.continue_window.is_none()),
        "{read:?}"
    );
    assert!(
        read.warnings
            .iter()
            .any(|warning| warning.contains("Every match in line 1")),
        "{:?}",
        read.warnings
    );
    let [line]: [serde_json::Value; 1] = related_rows(&read).try_into().expect("one optional read");
    assert_eq!(
        line["ranges"],
        serde_json::json!([{"startLine": 1, "endLine": 1}]),
        "{line}"
    );
    assert!(line.get("matchString").is_none(), "{line}");
    let line: LocalFetchQuery = serde_json::from_value(line).expect("a read");
    let pages = walk_exactly_once(&line, &paths, None, &view);
    assert_eq!(
        pages[0].0, 0,
        "the line read starts at the line's first byte"
    );
}

/// D3: every match in a long line has its window before the rest of the
/// line, in source order, on as few pages as hold them (one here: windows
/// that touch are one run, far ones follow behind a gap marker); a window
/// next to a redaction never cuts its marker; the walk is the line exactly
/// once.
#[test]
fn every_match_window_of_a_long_line_comes_before_the_rest() {
    let fixture = Fixture::new();
    let filler = positional(120_000);
    let line = format!(
        "NEEDLE{}SECRET{}NEEDLE{}NEEDLE{}NEEDLE{}SECRET{}NEEDLE",
        &filler[..30_000],
        &filler[30_000..30_020],
        // Two hits 40 bytes apart share one window.
        &filler[30_020..30_060],
        &filler[30_060..90_000],
        &filler[90_000..90_010],
        &filler[90_010..],
    );
    let path = fixture.write("bundle.min.js", format!("head\n{line}\ntail\n"));
    let paths = Paths(fixture.0.clone());
    let view = format!("{line}\n").replace("SECRET", "[REDACTED]");
    let hits: Vec<usize> = view.match_indices("NEEDLE").map(|(at, _)| at).collect();
    assert_eq!(hits.len(), 5);
    let query = qj(&path, json_fixture(r#"{"matchString": ["NEEDLE"]}"#));
    for window in [None, Some(1_000)] {
        let pages = walk_exactly_once(&query, &paths, window, &view);
        // First the windows, on one page: the line's first bytes, the pair,
        // the hit after it, the line's last bytes.
        assert!(pages[0].1.contains("NEEDLE"), "{window:?}: {:?}", pages[0]);
        // The gap markers name the selection's bytes, as its offsets do.
        let windows: Vec<(usize, String)> =
            octocode_tools_shared::source_view::pagination::placed_pieces(pages[0].0, &pages[0].1)
                .into_iter()
                .map(|(at, piece)| (at, piece.to_owned()))
                .collect();
        assert_eq!(
            windows.len(),
            4,
            "{window:?}: {:?}",
            &pages[..5.min(pages.len())]
        );
        assert!(
            windows.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{window:?}: windows in source order"
        );
        let shown: usize = windows
            .iter()
            .map(|(_, text)| text.matches("NEEDLE").count())
            .sum();
        assert_eq!(shown, hits.len(), "{window:?}: every match has its window");
        for (at, text) in &windows {
            assert!(
                text.len() <= WINDOW_PAGE_BYTES,
                "{window:?}: {at}+{}",
                text.len()
            );
            assert_eq!(
                text.matches("[REDACTED").count(),
                text.matches("[REDACTED]").count(),
                "{window:?}: a marker shows whole: {text}"
            );
        }
        assert_eq!(windows[0].0, 0, "{window:?}: a hit at the line start");
        // Q4: a first page holding every window leaves the rest of the line
        // to the line's own read, which walks the whole line, its matches
        // among it; else the required pages after the windows hold none.
        let rest_read = pages[0].1.contains(" not shown] ...");
        assert!(
            rest_read || pages[1..].iter().all(|(_, text)| !text.contains("NEEDLE")),
            "{window:?}: the rest holds no match"
        );
    }
}

/// A match read of a long line after a banner line (jquery.min.js) states
/// the bytes it selects, as its `total` counts them: its `total` is the
/// selection's size (the banner and its line break left out), its `offset`
/// and gap markers are the selection's bytes, and each piece is the
/// selection's bytes there. A plain read of the file states the file's.
#[test]
fn a_match_read_states_the_bytes_it_selects() {
    let fixture = Fixture::new();
    let banner = "/*! bundle v1 | (c) contributors | example.org/license */\n";
    let filler = positional(87_000);
    let line = format!(
        "{}NEEDLE{}NEEDLE{}NEEDLE{}",
        &filler[..20_000],
        &filler[20_000..60_000],
        &filler[60_000..80_000],
        &filler[80_000..]
    );
    let source = format!("{banner}{line}\n");
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    let wire =
        |read: &LocalFetchResult| serde_json::to_value(read).expect("row")["pagination"].clone();
    let plain = wire(&fetch(&q(&path), &paths));
    assert_eq!(plain["unit"], "bytes", "{plain}");
    assert_eq!(plain["total"], source.len(), "{plain}");
    let query = qj(&path, json_fixture(r#"{"matchString": ["NEEDLE"]}"#));
    let read = fetch(&query, &paths);
    let page = wire(&read);
    let selected = format!("{line}\n");
    assert_eq!(page["unit"], "bytes", "{page}");
    assert_eq!(
        page["total"],
        selected.len(),
        "the selection's size: {page}"
    );
    let at = page["offset"].as_u64().expect("offset") as usize;
    let text = read.content.as_deref().expect("content");
    let pieces = octocode_tools_shared::source_view::pagination::placed_pieces(at, text);
    assert!(pieces.len() > 1, "the hits share page one: {pieces:?}");
    for (at, piece) in pieces {
        assert_eq!(
            selected.get(at..at + piece.len()),
            Some(piece),
            "the selection's bytes at {at}"
        );
    }
    // The walk is the selection exactly once, as before.
    walk_exactly_once(&query, &paths, None, &selected);
}

/// A match a line page reaches after short context lines: the short lines
/// are page 1, the match's window is page 2, and the walk is the selection
/// exactly once.
#[test]
fn a_long_line_reached_after_context_lines_shows_its_match_next() {
    let fixture = Fixture::new();
    let filler = positional(100_000);
    let line = format!("{}NEEDLE_HIT{}", &filler[..80_000], &filler[80_000..]);
    let source = format!("head one\nhead two\n{line}\n");
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    let query = qj(
        &path,
        json_fixture(
            r#"{
                "matchString": ["NEEDLE_HIT"],
                "contextLines": {"before": 2, "after": 0}
            }"#,
        ),
    );
    let read = fetch(&query, &paths);
    assert!(
        related_rows(&read).is_empty(),
        "no optional prefix recovery"
    );
    let pages = walk_exactly_once(&query, &paths, None, &source);
    assert_eq!(pages[0], (0, "head one\nhead two\n".to_owned()));
    assert!(pages[1].1.contains("NEEDLE_HIT"), "{:?}", pages[1]);
    assert!(pages[1].1.len() <= WINDOW_PAGE_BYTES);
}

/// A hit within a window's margin of the line start: its window starts at
/// the line's first byte and the rest follows it.
#[test]
fn a_hit_near_the_line_start_is_a_window_from_the_first_byte() {
    let fixture = Fixture::new();
    let filler = positional(100_000);
    let line = format!("{}NEEDLE_HIT{}", &filler[..40], &filler[40..]);
    let path = fixture.write("bundle.min.js", format!("{line}\n"));
    let paths = Paths(fixture.0.clone());
    let query = qj(&path, json_fixture(r#"{"matchString": ["NEEDLE_HIT"]}"#));
    let pages = walk_exactly_once(&query, &paths, None, &format!("{line}\n"));
    assert_eq!(pages[0].0, 0);
    assert!(pages[0].1.contains("NEEDLE_HIT"));
    // Q4: page 1 shows the line's only match; its optional read walks the
    // whole line from its first byte.
    assert_eq!(
        pages[1].0, 0,
        "the line read starts at the line's first byte"
    );
}

/// A matched line one byte page holds whole is that page: nothing to put
/// first.
#[test]
fn a_matched_line_within_one_byte_page_is_one_page() {
    let fixture = Fixture::new();
    let line = format!("{}NEEDLE_HIT{}\n", "x".repeat(1_500), "y".repeat(1_500));
    let path = fixture.write("bundle.min.js", format!("head\n{line}tail\n"));
    let paths = Paths(fixture.0.clone());
    let query = qj(&path, json_fixture(r#"{"matchString": ["NEEDLE_HIT"]}"#));
    for window in [None, Some(600)] {
        let pages = walk_exactly_once(&query, &paths, window, &line);
        assert_eq!(pages.len(), 1, "{window:?}");
    }
}

/// D4: a plain read whose line page stops at a line too long for it fills
/// the page with that line's first bytes: one byte page from the read's
/// first byte, as long as any byte page, and the walk goes on inside the
/// line. Every byte once, in order.
#[test]
fn a_plain_read_fills_its_page_into_the_long_line() {
    let fixture = Fixture::new();
    let banner = "/*! bundle v1 | (c) contributors | example.org/license */\n";
    let source = format!("{banner}{}\nlast();\n", positional(87_000));
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    let read = fetch(&q(&path), &paths);
    let page = read.pagination.clone().expect("pagination");
    assert_eq!(page.unit, ReadProgressUnit::Bytes, "{page:?}");
    assert_eq!(page.offset, 0, "{page:?}");
    let full = octocode_tools_shared::source_view::pagination::LINE_PAGE_BYTES;
    // The room counts text as it serializes: a line break is two characters,
    // and each of the page's two lines renders behind its gutter.
    let gutters =
        2 * octocode_tools_shared::source_view::pagination::gutter_chars(source.lines().count());
    assert_eq!(page.length + 1 + gutters, full, "a full page: {page:?}");
    assert_eq!(
        read.source_line_ranges,
        vec![LineRange { start: 1, end: 2 }],
        "the page cites both lines it holds"
    );
    let pages = walk_exactly_once(&q(&path), &paths, None, &source);
    assert!(
        pages.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "a plain read walks in order"
    );
    assert_eq!(
        pages.len(),
        source.len().div_ceil(full) + 1,
        "the long line's pages, and the line after it"
    );
}

/// A line longer than a streamed window is reachable in full: a byte offset
/// past the window is a valid offset of the line, never `outOfRange`, and the
/// byte walk reaches every byte once.
#[test]
fn a_streamed_line_longer_than_its_window_is_read_to_its_last_byte() {
    let fixture = Fixture::new();
    let line = positional(octocode_runtime_base::security::SourceLimits::REAL.window + 900_000);
    // Streamed sources are those over the in-memory ceiling.
    let outside = (super::super::acquire::MAX_SOURCE_BYTES as usize).saturating_sub(line.len())
        / "outside\n".len()
        + 1_000;
    let path = fixture.write(
        "bundle.min.js",
        format!("{line}\ntail\n{}", "outside\n".repeat(outside)),
    );
    let paths = Paths(fixture.0.clone());
    let view = format!("{line}\n");

    let inside = qj(
        &path,
        json_fixture(
            r#"{
                "ranges": [{"startLine": 1, "endLine": 1}],
                "readProgress": {"unit": "bytes", "offset": 5000000}
            }"#,
        ),
    );
    let read = fetch(&inside, &paths);
    assert_eq!(read.status, ReadStatus::Success, "{read:?}");
    assert!(!read.out_of_range, "{read:?}");
    assert_eq!(
        read.content.as_deref(),
        Some(&view[5_000_000..5_000_000 + 16_384])
    );
    let page = read.pagination.expect("pagination");
    assert_eq!((page.offset, page.length), (5_000_000, 16_384), "{page:?}");
    assert_eq!(page.total_bytes, view.len(), "{page:?}");
    assert!(page.has_more, "{page:?}");

    // Only an offset past the line's last byte is out of range.
    let past = qj(
        &path,
        serde_json::json!({"ranges":[{"startLine":1,"endLine":1}], "readProgress":{"unit":"bytes","offset":view.len()}}),
    );
    let read = fetch(&past, &paths);
    assert!(read.out_of_range, "{read:?}");
    assert_eq!(read.pagination.expect("pagination").total_bytes, view.len());
}

/// A clasify capture keeps every page it reads, and every page reads, scans
/// and digests the whole source: its reader window holds the capture's whole
/// budget, so a selection within it is one page (one source pass), a single
/// line as much as many short ones. Under the caller's response share, one
/// long line read in 16 KiB byte pages cost one full pass per page.
#[test]
fn a_capture_reads_a_selection_within_its_budget_in_one_page() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let budget = 300_000;
    let caller = octocode_runtime_base::execution::ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
        response_window: Some(131_072),
        github_credential: None,
    };
    let reader = octocode_runtime_base::response::page_windows::reader_context(&caller, budget);
    assert_eq!(reader.deadline, caller.deadline, "the call's own deadline");
    let one_line = positional(budget);
    let many_lines = positional(budget - budget / 50)
        .as_bytes()
        .chunks(49)
        .map(|chunk| format!("{}\n", std::str::from_utf8(chunk).expect("ascii")))
        .collect::<String>();
    for (name, source) in [("bundle.min.js", one_line), ("rows.txt", many_lines)] {
        assert!(source.len() <= budget, "{name} fits the budget");
        let path = fixture.write(name, &source);
        let read = execute_local_fetch(
            &q(&path),
            &paths,
            &Safe,
            &NeverCancel,
            reader.response_window,
            false,
        );
        assert_eq!(read.status, ReadStatus::Success, "{name}: {read:?}");
        assert!(
            read.next
                .as_ref()
                .and_then(|next| next.continue_window.as_ref())
                .is_none(),
            "{name}: one page, {:?}",
            read.pagination
        );
        assert_eq!(read.content.as_deref(), Some(source.as_str()), "{name}");
    }
}

/// Tiny windows and multi-line matches must not need optional related reads
/// or client-side slicing to reconstruct the selected Unicode evidence: the
/// required pages are the selection exactly once, each at the place it
/// states, the match's window first.
#[test]
fn required_pages_reconstruct_long_unicode_matched_lines_exactly_once() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let prefix = "α😀界".repeat(5_000);
    for (name, selected, pattern) in [
        (
            "one.txt",
            format!("{prefix}needleTOKEN{}\n", " Ω".repeat(40)),
            "needleTOKEN",
        ),
        (
            "two.txt",
            format!("{prefix}needleTOKEN\nsecond😀{}\n", "β".repeat(5_000)),
            "needleTOKEN\nsecond",
        ),
    ] {
        let path = fixture.write(name, format!("outside before\n{selected}outside after\n"));
        for window in [80, 600, 1_000] {
            let query = qj(
                &path,
                serde_json::json!({
                    "matchString":[pattern], "contextLines":{"before":0,"after":0}
                }),
            );
            let pages = walk_exactly_once(&query, &paths, Some(window), &selected);
            assert!(
                pages[0].1.contains("needleTOKEN"),
                "{name}, response window {window}: {:?}",
                pages[0]
            );
        }
    }
}

/// D1: a selection (`ranges` or `matchString`) that ends on a long line
/// which is not the file's last reaches that line's end: the walk (with the
/// line's optional read, for a match read whose first page shows every
/// window) is the selection exactly once, its last page states
/// `hasMore:false`, and every page that states `hasMore:true` carries its
/// next call ([`walk_exactly_once`] checks the wire of each page).
#[test]
fn a_selection_ending_on_a_long_line_ends_its_walk() {
    let fixture = Fixture::new();
    let filler = positional(40_000);
    let line = format!("{}NEEDLE_HIT{}", &filler[..20_000], &filler[20_000..]);
    let source = format!("{line}\nshort two\nshort three\n");
    let path = fixture.write("longascii.txt", &source);
    let paths = Paths(fixture.0.clone());
    for selector in [
        json_fixture(r#"{"ranges": [{"startLine": 1, "endLine": 1}]}"#),
        json_fixture(
            r#"{
                "matchString": ["NEEDLE_HIT"],
                "contextLines": {"before": 0, "after": 0}
            }"#,
        ),
    ] {
        let query = qj(&path, selector.clone());
        for window in [Some(300), Some(2_500), None] {
            let pages = walk_exactly_once(&query, &paths, window, &format!("{line}\n"));
            assert!(pages.len() > 1, "{selector} at {window:?}: a byte walk");
        }
    }
}

/// L1: a matched long line that is not the read's last hit does not stand
/// between its window and the next hit. Every required page holds a match
/// (none is a page of the long line's unmatched bytes), the page after the
/// long line's windows is the view's next line, and each long line's rest is
/// its own optional read: the required pages and those reads are the
/// selection exactly once ([`walk_exactly_once`] follows both).
#[test]
fn a_matched_long_line_does_not_delay_the_next_hit() {
    let fixture = Fixture::new();
    let filler = positional(48_000);
    let long = |at: usize| format!("{}NEEDLE_HIT{}", &filler[..at], &filler[at..]);
    let selected = format!(
        "{}\nshort NEEDLE_HIT two\n{}\nNEEDLE_HIT last\n",
        long(20_000),
        long(30_000)
    );
    let path = fixture.write("hits.txt", format!("first\n{selected}after\n"));
    let paths = Paths(fixture.0.clone());
    let query = qj(
        &path,
        json_fixture(
            r#"{
                "matchString": ["NEEDLE_HIT"],
                "contextLines": {"before": 0, "after": 0}
            }"#,
        ),
    );
    for window in [Some(2_500), None] {
        let mut page_query = query.clone();
        let (mut hits, mut lines_read) = (0, Vec::new());
        loop {
            let read = execute_local_fetch(&page_query, &paths, &Safe, &NeverCancel, window, false);
            assert_eq!(read.status, ReadStatus::Success, "{read:?}");
            let text = read.content.as_deref().expect("content");
            let shown = text.matches("NEEDLE_HIT").count();
            assert!(shown > 0, "{window:?}: a required page without a match");
            hits += shown;
            lines_read.extend(
                related_rows(&read)
                    .into_iter()
                    .map(|row| row["ranges"].clone()),
            );
            let Some(next) = read.next.and_then(|next| next.continue_window) else {
                break;
            };
            page_query = next.query;
        }
        assert_eq!(hits, selected.matches("NEEDLE_HIT").count(), "{window:?}");
        assert_eq!(
            lines_read,
            [
                serde_json::json!([{"startLine": 2, "endLine": 2}]),
                serde_json::json!([{"startLine": 4, "endLine": 4}]),
            ],
            "{window:?}: each long line's rest is its own read"
        );
        walk_exactly_once(&query, &paths, window, &selected);
    }
}

/// A page of several match windows of one long line states what it shows:
/// its `length` is the source bytes of its windows (not the span from its
/// first window to its last, which later pages show), and `returnedLines`
/// counts the one source line, not the gap markers between its windows.
#[test]
fn a_page_of_match_windows_states_the_bytes_and_lines_it_shows() {
    let fixture = Fixture::new();
    let filler = positional(300_000);
    let line = format!(
        "{}NEEDLE{}NEEDLE{}NEEDLE{}",
        &filler[..50_000],
        &filler[50_000..150_000],
        &filler[150_000..250_000],
        &filler[250_000..]
    );
    let path = fixture.write("bundle.min.js", &line);
    let paths = Paths(fixture.0.clone());
    let read = fetch(
        &qj(&path, json_fixture(r#"{"matchString": ["NEEDLE"]}"#)),
        &paths,
    );
    assert_eq!(read.status, ReadStatus::Success, "{read:?}");
    let page = read.pagination.clone().expect("pagination");
    let text = read.content.as_deref().expect("content");
    let pieces = octocode_tools_shared::source_view::pagination::placed_pieces(page.offset, text);
    assert!(pieces.len() > 1, "one page shows several windows: {text}");
    let shown: usize = pieces.iter().map(|(_, piece)| piece.len()).sum();
    assert_eq!(page.length, shown, "{page:?}");
    assert_eq!(read.returned_lines, Some(1), "{read:?}");
    // Q4: every match of the read's last line is on this page, so the rest
    // of the line is the related read, not a page: the gaps say so.
    assert!(!page.has_more, "no page follows: {page:?}");
    assert!(text.contains(" not shown] ..."), "{text:.300}");
    assert_eq!(related_rows(&read).len(), 1, "the line's read: {read:?}");
}

/// A line longer than a line page is walked in byte pages as large as the
/// response window the read is served in, as a page of many lines is: a fixed
/// page size under a wide window multiplies the calls a walk takes. The walk
/// still reaches every byte once, and a secret on either side of any page
/// edge stays redacted.
#[test]
fn a_long_line_pages_as_wide_as_the_response_window() {
    const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let window = 500_000;
    let budget = octocode_tools_shared::source_view::pagination::line_page_bytes(Some(window));
    let filler = positional(4 * budget);
    let secret = format!("var token=\"{TOKEN}\";");
    let mut line = secret.clone();
    let mut from = 0;
    // Secrets at the line's start, middle and end, and where pages of about
    // the budget, or of half of it, end.
    for at in (1..8).map(|half| half * budget / 2 - 30) {
        line.push_str(&filler[from..at]);
        line.push_str(&secret);
        from = at;
    }
    line.push_str(&filler[from..]);
    line.push_str(&secret);
    let source = format!("{line}\n");
    let fixture = Fixture::new();
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let view = security
        .redact_source_lines(&source, &path)
        .expect("scan")
        .0
        .into_owned();
    assert!(
        !view.contains(TOKEN),
        "the scan redacts the fixture's secrets"
    );
    let markers = view.matches(octocode_security::REDACTION_PREFIX).count();
    assert_eq!(
        markers,
        source.matches(TOKEN).count(),
        "each secret is one placeholder"
    );
    let pages = walk_exactly_once_with(&q(&path), &paths, &security, Some(window), &view);
    let (last, full) = pages.split_last().expect("a page");
    for (at, text) in full {
        assert!(
            2 * text.len() >= budget,
            "the page at {at} holds {} bytes of a {budget}-character budget",
            text.len()
        );
    }
    assert!(!last.1.is_empty());
    // No fragment of a secret shows on any page, at its edges included.
    let fragment = &TOKEN[..8];
    assert!(
        pages.iter().all(|(_, text)| !text.contains(fragment)),
        "no page shows a secret"
    );
    let shown = pages
        .iter()
        .map(|(_, text)| text.matches(octocode_security::REDACTION_PREFIX).count())
        .sum::<usize>();
    assert_eq!(shown, markers, "every placeholder shows whole on one page");
}

/// A streamed source's long line pages as wide as the response window too:
/// each byte page's window holds the page its room takes, so a page under a
/// wide window is not cut to a fixed window size. Every byte once.
#[test]
fn a_streamed_long_line_pages_as_wide_as_the_response_window() {
    let window = 2_000_000;
    let room = octocode_tools_shared::source_view::pagination::line_page_bytes(Some(window));
    // Streamed sources are those over the in-memory ceiling.
    let line = positional(super::super::acquire::MAX_SOURCE_BYTES as usize + 1_000);
    let fixture = Fixture::new();
    let path = fixture.write("bundle.min.js", format!("{line}\n"));
    let paths = Paths(fixture.0.clone());
    let query = qj(
        &path,
        json_fixture(r#"{"ranges": [{"startLine": 1, "endLine": 1}]}"#),
    );
    let pages = walk_exactly_once(&query, &paths, Some(window), &format!("{line}\n"));
    let (_, full) = pages.split_last().expect("a page");
    for (at, text) in full {
        assert!(
            2 * text.len() >= room,
            "the page at {at} holds {} bytes of a {room}-character room",
            text.len()
        );
    }
}

/// A hit next to a line too long to show whole: its `contextLines` window
/// stops before that line, so the hit is on page 1 (a 21-char hit arrived on
/// page 19 after 113,636 chars of its neighbour), the warning names the
/// line, and the needed related read returns every context line left out.
#[test]
fn a_long_context_line_is_left_out_of_the_window_and_read_on_request() {
    let fixture = Fixture::new();
    let long = positional(100_000);
    let source = format!("head\n{long}\nfunction needleHere() {{}}\n{long}\ntail\n");
    let path = fixture.write("bundle.js", &source);
    let paths = Paths(fixture.0.clone());
    let query = qj(
        &path,
        json_fixture(r#"{"matchString":["needleHere"],"contextLines":{"before":2,"after":2}}"#),
    );
    let read = fetch(&query, &paths);
    assert_eq!(read.status, ReadStatus::Success, "{read:?}");
    let text = read.content.as_deref().expect("content");
    assert!(text.contains("needleHere"), "{text:.300}");
    assert!(text.len() < 1_000, "{} bytes", text.len());
    assert!(
        read.warnings
            .iter()
            .any(|warning| warning
                .starts_with("contextLines: line 2 (100001 bytes), 4 (100001 bytes)")),
        "{:?}",
        read.warnings
    );
    let left_out = read
        .next
        .as_ref()
        .and_then(|next| next.read.as_ref())
        .expect("the read of the left-out context");
    assert_eq!(
        local_fetch_query::line_ranges(&left_out.query),
        [
            LineRange { start: 1, end: 2 },
            LineRange { start: 4, end: 5 }
        ]
    );
}

/// The standing bar's sizes: a match deep in a one-megabyte line is on
/// page 1, inside a byte window whose place the page states, the line's rest
/// one optional read whose walk is the line exactly once; a match deep in a
/// 300,000-line file is on page 1 with its line number, and a whole read of
/// that file stays one bounded page with its next.
#[test]
fn a_deep_hit_in_a_megabyte_line_or_a_300k_line_file_is_on_page_one() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let filler = positional(1 << 20);
    let hit_at = 900_000;
    let line = format!("{}NEEDLE_HIT{}", &filler[..hit_at], &filler[hit_at..]);
    let path = fixture.write("huge.min.js", format!("{line}\n"));
    let view = format!("{line}\n");
    let read = fetch(
        &qj(&path, json_fixture(r#"{"matchString": ["NEEDLE_HIT"]}"#)),
        &paths,
    );
    let page = read.pagination.clone().expect("pagination");
    let text = read.content.as_deref().expect("content");
    assert!(
        text.contains("NEEDLE_HIT") && text.len() <= WINDOW_PAGE_BYTES,
        "{text:.200}"
    );
    assert_eq!(page.unit, ReadProgressUnit::Bytes, "{page:?}");
    assert!(
        page.offset <= hit_at && hit_at + "NEEDLE_HIT".len() <= page.offset + page.length,
        "{page:?}"
    );
    assert!(!page.has_more, "{page:?}");
    let [rest]: [serde_json::Value; 1] = related_rows(&read).try_into().expect("one optional read");
    let rest: LocalFetchQuery = serde_json::from_value(rest).expect("a read");
    walk_exactly_once(&rest, &paths, Some(200_000), &view);

    let lines: String = (1..=300_000)
        .map(|at| {
            if at == 250_000 {
                format!("line {at} NEEDLE_HIT\n")
            } else {
                format!("line {at}\n")
            }
        })
        .collect();
    let path = fixture.write("huge.log", &lines);
    let read = fetch(
        &qj(&path, json_fixture(r#"{"matchString": ["NEEDLE_HIT"]}"#)),
        &paths,
    );
    assert_eq!(read.matched_lines, [250_000], "{read:?}");
    assert!(
        read.content
            .as_deref()
            .is_some_and(|text| text.contains("NEEDLE_HIT"))
    );
    assert!(
        read.next
            .as_ref()
            .is_none_or(|next| next.continue_window.is_none()),
        "{read:?}"
    );
    let whole = fetch(&q(&path), &paths);
    let room = octocode_runtime_base::response::page_windows::page_budget(None);
    assert!(
        whole
            .content
            .as_deref()
            .is_some_and(|text| octocode_runtime_base::response::cut::escaped_len(text) <= room),
        "a page within the automatic page's {room} chars"
    );
    assert_eq!(whole.total_lines, Some(300_000));
    assert!(
        whole
            .next
            .as_ref()
            .is_some_and(|next| next.continue_window.is_some())
    );
}

/// The wire `pagination` of every page of `query`'s walk under the response
/// `window`, with the first page's `totalLines` (a lines window states its
/// total only when it differs from that).
fn wire_windows(
    query: &LocalFetchQuery,
    paths: &impl PathAccess,
    window: Option<usize>,
) -> (Vec<serde_json::Value>, Option<u64>) {
    let mut query = query.clone();
    let mut windows = Vec::new();
    let mut total_lines = None;
    loop {
        let read = execute_local_fetch(&query, paths, &Safe, &NeverCancel, window, false);
        assert_eq!(read.status, ReadStatus::Success, "{read:?}");
        let wire = serde_json::to_value(&read).expect("row");
        total_lines = total_lines.or_else(|| wire["totalLines"].as_u64());
        windows.push(wire["pagination"].clone());
        let Some(next) = read.next.and_then(|next| next.continue_window) else {
            break;
        };
        query = next.query;
        assert!(windows.len() < 2_000, "the walk ends");
    }
    (windows, total_lines)
}

/// One read's pages state their windows in one coordinate, so a client
/// that trusts `pagination` sees them tile the body once: one `unit`, one
/// `total`, each page starting where the page before it ended, the first at
/// 0 and the last ending at the total. A read that pages a line too long for
/// one page in bytes states its line pages in the same bytes, wherever the
/// long line sits (first, mid-file, last, alone).
#[test]
fn every_page_of_a_read_states_one_unit_and_tiles_its_total() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let long = positional(40_000);
    let short: String = (1..=400).map(|n| format!("short line {n}\n")).collect();
    for source in [
        format!("first line\n{long}\nlast line\n"),
        format!("{short}{long}\n{short}"),
        format!("{long}\n{short}"),
        format!("{short}{long}"),
        long.clone(),
        short.clone(),
    ] {
        let path = fixture.write("long.txt", &source);
        for window in [None, Some(8_000), Some(2_500)] {
            let (windows, total_lines) = wire_windows(&q(&path), &paths, window);
            let units: std::collections::BTreeSet<&str> = windows
                .iter()
                .map(|page| page["unit"].as_str().expect("a text window"))
                .collect();
            assert_eq!(units.len(), 1, "one unit at {window:?}: {windows:?}");
            let totals: std::collections::BTreeSet<u64> = windows
                .iter()
                .map(|page| page["total"].as_u64().or(total_lines).expect("a total"))
                .collect();
            assert_eq!(totals.len(), 1, "one total at {window:?}: {windows:?}");
            let total = *totals.first().expect("a total");
            let mut end = 0;
            for page in &windows {
                assert_eq!(
                    page["offset"].as_u64(),
                    Some(end),
                    "contiguous: {windows:?}"
                );
                end += page["length"].as_u64().expect("length");
            }
            assert_eq!(end, total, "the walk ends at its total: {windows:?}");
        }
    }
}

/// A `ranges` read that pages a line in bytes states its pages in the bytes
/// it selects, as its `total` counts them: one `unit`, one `total` (the
/// selected lines' size), each page starting where the page before it ended,
/// the first at 0 and the last ending at the total (review: the pages named
/// the file's bytes under the file's size, so a walk of a range ended short
/// of its total). Rows keep their file line numbers.
#[test]
fn a_range_read_states_its_pages_in_the_bytes_it_selects() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let short = |from: usize, to: usize| -> String {
        (from..=to).map(|n| format!("short line {n}\n")).collect()
    };
    let source = format!(
        "{}{}\n{}",
        short(1, 400),
        positional(40_000),
        short(402, 800)
    );
    let path = fixture.write("long.txt", &source);
    for (first, last) in [(300, 500), (300, 401), (401, 401), (401, 500), (300, 800)] {
        let selected: String = source
            .split_inclusive('\n')
            .skip(first - 1)
            .take(last + 1 - first)
            .collect();
        let query: LocalFetchQuery = serde_json::from_value(serde_json::json!({
            "path": path, "ranges": [{"startLine": first, "endLine": last}]
        }))
        .expect("query");
        for window in [None, Some(8_000), Some(2_500)] {
            let (windows, total_lines) = wire_windows(&query, &paths, window);
            let at = format!("lines {first}-{last} at {window:?}: {windows:?}");
            let units: std::collections::BTreeSet<&str> = windows
                .iter()
                .map(|page| page["unit"].as_str().expect("a text window"))
                .collect();
            assert_eq!(units.len(), 1, "one unit, {at}");
            let totals: std::collections::BTreeSet<u64> = windows
                .iter()
                .map(|page| page["total"].as_u64().or(total_lines).expect("a total"))
                .collect();
            assert_eq!(totals.len(), 1, "one total, {at}");
            let total = *totals.first().expect("a total");
            assert_eq!(total, selected.len() as u64, "the selection's size, {at}");
            let mut end = 0;
            for page in &windows {
                assert_eq!(page["offset"].as_u64(), Some(end), "contiguous, {at}");
                end += page["length"].as_u64().expect("length");
            }
            assert_eq!(end, total, "the walk ends at its total, {at}");
        }
    }
}

/// A read of several `ranges` whose middle one holds a line too long for a
/// line page reaches every selected row once, in order: the long line's
/// byte pages hand back to line paging at the row after it, counted as line
/// pages count rows, never the omission rows between ranges (review: the
/// hand-back counted them, so the walk skipped one row per range before the
/// long line), and its pages tile the bytes it selects.
#[test]
fn a_multi_range_walk_resumes_after_a_long_line_at_its_next_row() {
    let fixture = Fixture::new();
    let paths = Paths(fixture.0.clone());
    let lines: Vec<String> = (1..=100)
        .map(|n| match n {
            50 => positional(40_000),
            _ => format!("line {n}"),
        })
        .collect();
    let path = fixture.write("multi.txt", format!("{}\n", lines.join("\n")));
    for ranges in [
        vec![(1, 5), (45, 55), (90, 95)],
        vec![(1, 5), (10, 12), (45, 55), (90, 95)],
    ] {
        let selected: Vec<&str> = ranges
            .iter()
            .flat_map(|&(first, last)| lines[first - 1..last].iter().map(String::as_str))
            .collect();
        let query: LocalFetchQuery = serde_json::from_value(serde_json::json!({
            "path": path,
            "ranges": ranges
                .iter()
                .map(|&(first, last)| serde_json::json!({"startLine": first, "endLine": last}))
                .collect::<Vec<_>>(),
        }))
        .expect("query");
        for window in [None, Some(8_000), Some(2_500)] {
            let (mut next, mut shown, mut windows) = (query.clone(), String::new(), Vec::new());
            loop {
                let read = execute_local_fetch(&next, &paths, &Safe, &NeverCancel, window, false);
                assert_eq!(read.status, ReadStatus::Success, "{read:?}");
                windows.push(serde_json::to_value(&read).expect("row")["pagination"].clone());
                shown.push_str(read.content.as_deref().unwrap_or_default());
                let Some(call) = read.next.and_then(|next| next.continue_window) else {
                    break;
                };
                next = call.query;
                assert!(windows.len() < 500, "the walk ends");
            }
            let at = format!("{ranges:?} at {window:?}: {windows:?}");
            let rows: Vec<&str> = shown
                .lines()
                .filter(|line| !(line.starts_with("... [lines ") && line.ends_with("] ...")))
                .collect();
            assert_eq!(rows, selected, "every selected row once, in order, {at}");
            let totals: std::collections::BTreeSet<u64> = windows
                .iter()
                .filter_map(|page| page["total"].as_u64())
                .collect();
            assert_eq!(totals.len(), 1, "one total, {at}");
            let total = *totals.first().expect("a total");
            assert_eq!(total, shown.len() as u64, "the selection's bytes, {at}");
            let mut end = 0;
            for page in &windows {
                assert_eq!(page["offset"].as_u64(), Some(end), "contiguous, {at}");
                end += page["length"].as_u64().expect("length");
            }
            assert_eq!(end, total, "the walk ends at its total, {at}");
        }
    }
}
