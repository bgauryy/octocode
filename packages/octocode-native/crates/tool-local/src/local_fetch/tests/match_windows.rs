//! The windows around `matchString` hits: context, omission markers, byte
//! windows on minified lines, and the ranges each page cites.

use super::*;
use octocode_test_support::json_fixture;

#[test]
fn exact_line_and_continuation_union() {
    let t = Fixture::new();
    let p = t.0.join("a.txt");
    fs::write(&p, "one\ntwo 😀\nthree\n").expect("test fixture operation should succeed");
    let paths = Paths(t.0.clone());
    let mut req = q(&p);

    let mut joined = String::new();
    loop {
        let r = execute_local_fetch(&req, &paths, &Safe, &NeverCancel, Some(4), false);
        assert_eq!(r.status, ReadStatus::Success);
        joined.push_str(
            r.content
                .as_deref()
                .expect("test fixture operation should succeed"),
        );
        let Some(next) = r.next.and_then(|n| n.continue_window) else {
            break;
        };
        req = next.query;
    }
    assert_eq!(joined, "one\ntwo 😀\nthree\n");
}

#[test]
fn regex_line_anchors_match_every_line() {
    let t = Fixture::new();
    let p = t.0.join("Cargo.toml");
    fs::write(&p, "[package]\nversion = \"1\"\n[dep]\nversion = \"2\"\n")
        .expect("test fixture operation should succeed");
    let paths = Paths(t.0.clone());
    let mut req = q(&p);
    amend(
        &mut req,
        json_fixture(r#"{"matchString": ["^version.*\"$"]}"#),
    );
    amend(
        &mut req,
        serde_json::json!({"regexEngine":Some(octocode_contract_types::RegexEngine::Rust)}),
    );
    amend(
        &mut req,
        json_fixture(r#"{"contextLines": {"before": 0, "after": 0}}"#),
    );
    let wire = serde_json::to_value(fetch(&req, &paths)).expect("serializable");
    assert_eq!(shown_hits(&wire), json_fixture(r#"[2, 4]"#));
}

#[test]
fn match_windows_are_separated_by_omission_marker() {
    let t = Fixture::new();
    let (paths, req) = hit_lines(&t, 30, &[3, 25]);
    let wire = serde_json::to_value(fetch(&req, &paths)).expect("serializable");
    assert_eq!(
        wire["content"],
        "l2\nhit3\nl4\n... [lines 5-23 not requested] ...\nl24\nhit25\nl26\n"
    );
    assert_eq!(
        wire["sourceLineRanges"],
        json_fixture(r#"[{"line": 2, "endLine": 4}, {"line": 24, "endLine": 26}]"#)
    );
    assert_eq!(wire["matchedLines"], json_fixture(r#"[3, 25]"#));
}

#[test]
fn adjacent_match_windows_have_no_marker() {
    let t = Fixture::new();
    let (paths, req) = hit_lines(&t, 10, &[3, 5]);
    let wire = serde_json::to_value(fetch(&req, &paths)).expect("serializable");
    assert_eq!(wire["content"], "l2\nhit3\nl4\nhit5\nl6\n");
    assert_eq!(
        wire["sourceLineRanges"],
        json_fixture(r#"[{"line": 2, "endLine": 6}]"#)
    );
}

#[test]
fn omission_marker_survives_redaction() {
    let t = Fixture::new();
    let p = t.0.join("a.txt");
    fs::write(
        &p,
        numbered(10)
            .replace("l2\n", "hit\n")
            .replace("l9\n", "hit SECRET\n"),
    )
    .expect("test fixture operation should succeed");
    let paths = Paths(t.0.clone());
    let mut req = q(&p);
    amend(&mut req, json_fixture(r#"{"matchString": ["hit"]}"#));
    amend(
        &mut req,
        json_fixture(r#"{"contextLines": {"before": 0, "after": 0}}"#),
    );
    let r = fetch(&req, &paths);
    assert_eq!(
        r.content.as_deref(),
        Some("hit\n... [lines 3-8 not requested] ...\nhit [REDACTED]\n")
    );
    // Redaction keeps line counts, so the anchors stay; the warning says
    // the text is not verbatim.
    assert_eq!(
        r.source_line_ranges,
        vec![
            LineRange { start: 2, end: 2 },
            LineRange { start: 9, end: 9 }
        ]
    );
    assert!(
        r.warnings
            .iter()
            .any(|w| w == octocode_runtime_base::security::REDACTED_MARK),
        "{:?}",
        r.warnings
    );
}

#[test]
fn paged_match_windows_map_source_ranges_around_marker() {
    let t = Fixture::new();
    let (paths, req) = hit_lines(&t, 30, &[3, 25]);
    let expected = fetch(&req, &paths);
    let mut query = req;
    let mut content = String::new();
    let mut lines = Vec::new();
    let mut pages = 0;
    loop {
        let row = execute_local_fetch(&query, &paths, &Safe, &NeverCancel, Some(56), false);
        assert_eq!(row.error_code, None, "{row:?}");
        content.push_str(row.content.as_deref().expect("content"));
        for range in &row.source_line_ranges {
            lines.extend(range.start..=range.end);
        }
        pages += 1;
        assert!(pages < 10);
        let Some(next) = row.next.and_then(|next| next.continue_window) else {
            break;
        };
        query = next.query;
    }
    assert!(pages > 1);
    // A page never starts or ends on a window separator, so the walk holds
    // the one-page read's source rows.
    let rows: String = expected
        .content
        .as_deref()
        .expect("content")
        .split_inclusive('\n')
        .filter(|line| !octocode_runtime_base::response::numbered::is_separator(line))
        .collect();
    assert_eq!(content, rows);
    assert_eq!(lines, vec![2, 3, 4, 24, 25, 26]);
}

/// Required pages reach every selected byte once, including the prefix
/// before a match inside an oversized line and the requested context.
#[test]
fn long_line_matches_preserve_every_byte_and_explicit_context() {
    let fixture = Fixture::new();
    let line = format!(
        "{}needle{}needle{}\n",
        "x".repeat(6000),
        "y".repeat(6000),
        "z".repeat(6000)
    );
    let source = format!("before\n{line}after\n");
    let path = fixture.write("bundle.min.js", &source);
    let paths = Paths(fixture.0.clone());
    for context in [0, 1] {
        let request = qj(
            &path,
            serde_json::json!({"matchString":["needle"],"contextLines":{"before":context,"after":context}}),
        );
        let view = if context == 0 { &line } else { &source };
        let pages = walk_exactly_once(&request, &paths, Some(1000), view);
        // The window pages: up to the one that leaves the rest of its line
        // to the line's read (Q4), else the pages before the rest.
        let windows = pages
            .iter()
            .position(|(_, text)| text.contains(" not shown] ..."))
            .map_or_else(
                || {
                    pages
                        .iter()
                        .take_while(|(_, text)| text.len() < 1_000)
                        .count()
                },
                |at| at + 1,
            );
        let hits: usize = pages[..windows]
            .iter()
            .map(|(_, text)| text.matches("needle").count())
            .sum();
        assert_eq!(hits, 2, "context {context}: both windows before the rest");
    }
}

#[test]
fn multiline_matches_preserve_every_matched_source_line() {
    let t = Fixture::new();
    let p = t.0.join("a.txt");
    fs::write(&p, "before\nfirst\nsecond\nafter\n").expect("fixture");
    let paths = Paths(t.0.clone());
    for (pattern, is_regex) in [("first\nsecond", false), (r"first\nsecond", true)] {
        let mut req = q(&p);
        amend(&mut req, serde_json::json!({"matchString":[pattern]}));
        amend(
            &mut req,
            serde_json::json!({"regexEngine":is_regex.then_some(octocode_contract_types::RegexEngine::Rust)}),
        );
        amend(
            &mut req,
            json_fixture(r#"{"contextLines": {"before": 0, "after": 0}}"#),
        );
        let wire = serde_json::to_value(fetch(&req, &paths)).expect("serializable");
        assert_eq!(wire["content"], "first\nsecond\n", "{pattern:?}: {wire}");
        assert_eq!(shown_hits(&wire), json_fixture(r#"[2, 3]"#));
        assert_eq!(
            wire["sourceLineRanges"],
            json_fixture(r#"[{"line": 2, "endLine": 3}]"#)
        );
    }
}

/// A minified page's rows state its match windows, as an exact page's do, so
/// it lists no window again, on this page or a later one; each hit is still
/// marked once, on the page that shows it.
#[test]
fn a_minified_page_lists_no_window_its_rows_state() {
    let fixture = Fixture::new();
    let source: String = (1..=120)
        .map(|n| {
            let name = if n % 3 == 0 { "skip" } else { "needle" };
            format!("    export const {name}{n}   =    {n};    // row {n}\n")
        })
        .collect();
    let path = fixture.write("a.ts", &source);
    let paths = Paths(fixture.0.clone());
    for before in [0, 1] {
        let mut query = qj(
            &path,
            serde_json::json!({
                "matchString": ["needle"], "view": "auto",
                "contextLines": {"before": before, "after": 0}
            }),
        );
        let (mut pages, mut marked) = (0, Vec::new());
        loop {
            let out = execute_local_fetch(&query, &paths, &Safe, &NeverCancel, Some(1_200), false);
            let row = serde_json::to_value(&out).expect("row");
            assert_eq!(row["minified"], true, "{row}");
            assert!(row.get("matchRanges").is_none(), "{row}");
            marked.extend(out.matched_lines);
            pages += 1;
            let Some(next) = out.next.and_then(|next| next.continue_window) else {
                break;
            };
            query = next.query;
        }
        assert!(pages > 1, "the fixture pages");
        let hits: Vec<usize> = (1..=120).filter(|n| n % 3 != 0).collect();
        assert_eq!(marked, hits);
    }
}

/// Each page names only the matched windows and lines it shows: a later
/// page never restates what an earlier page sent.
#[test]
fn match_ranges_cover_only_the_page_that_shows_them() {
    let fixture = Fixture::new();
    let source = numbered(300)
        .replace("\nl10\n", "\nl10 needle\n")
        .replace("\nl250\n", "\nl250 needle\n");
    let path = fixture.write("a.txt", &source);
    let paths = Paths(fixture.0.clone());
    let mut query = qj(
        &path,
        json_fixture(
            r#"{
                "matchString": ["needle"],
                "contextLines": {"before": 2, "after": 2}
            }"#,
        ),
    );
    let mut matched = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let out = execute_local_fetch(&query, &paths, &Safe, &NeverCancel, Some(32), false);
        assert_eq!(out.error_code, None);
        for range in &out.source_line_ranges {
            for line in range.start..=range.end {
                assert!(seen.insert(line), "duplicate source line {line}");
            }
        }
        matched.extend(out.matched_lines);
        let Some(next) = out.next.and_then(|next| next.continue_window) else {
            break;
        };
        query = next.query;
    }
    assert_eq!(matched, vec![10, 250]);
    assert_eq!(seen, (8..=12).chain(248..=252).collect());
}
