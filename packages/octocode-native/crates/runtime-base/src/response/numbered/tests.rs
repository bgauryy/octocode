use super::*;

/// Whether `content` is in numbered form: rows the shared reader reads
/// ([`numbered_row`]) in ascending order; a [`GAP`] line stands for the
/// lines between its neighbours' numbers, and a number skipped without one
/// for an empty line.
fn is_numbered(content: &str) -> bool {
    let mut expected: Option<u64> = None;
    let mut gap = false;
    let mut numbered = 0usize;
    for record in content.split_inclusive('\n') {
        if record.trim_end_matches(['\n', '\r']) == GAP.trim_end() {
            if gap {
                return false;
            }
            gap = true;
            continue;
        }
        let Some(NumberedRow { line, .. }) = numbered_row(record) else {
            return false;
        };
        match expected {
            Some(next) if gap && line <= next => return false,
            Some(next) if !gap && line < next => return false,
            _ => {}
        }
        gap = false;
        expected = Some(line + 1);
        numbered += 1;
    }
    numbered > 0
}
use octocode_test_support::json_fixture;
use serde_json::json;

/// Text lines a row must carry byte for byte: lines that open with what a
/// gutter is made of (digits, `:`, `-`, a tab), empty and blank lines, a
/// CRLF line, non-ASCII text and a megabyte line.
fn hard_lines() -> Vec<String> {
    let mut lines: Vec<String> = [
        "",
        "\n",
        "\r\n",
        "12",
        "12:x",
        "12-x",
        "7-9:span-like",
        ":",
        "-",
        "--",
        ":colon\n",
        "-dash\n",
        "\tTab\n",
        "\t",
        "0",
        "007\t",
        "line\r\n",
        "üñï 文字 🙂\n",
        " lead\n",
        "... [lines 3-8 not requested] ...\n",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    lines.push(format!("{}\n", "ü1:-\t".repeat(200_000)));
    lines
}

/// The one row grammar round-trips: any text line written as a numbered row
/// of either mark at any line reads back as that line, mark and text, and
/// its published size is [`row_units`].
#[test]
fn every_text_line_round_trips_through_its_numbered_row() {
    for text in hard_lines() {
        for line in [1, 9, 10, 4_096, u64::MAX] {
            for mark in [Mark::Selected, Mark::Context] {
                let mut row = String::new();
                push_row(&mut row, line, mark, &text);
                assert_eq!(
                    numbered_row(&row),
                    Some(NumberedRow {
                        line,
                        mark,
                        text: &text
                    }),
                    "{line} {mark:?} {:?}",
                    text.get(..40).unwrap_or(&text)
                );
                assert_eq!(
                    row_units(line, &text),
                    octocode_engine::json_size::string_body_units(&row),
                    "{line} {:?}",
                    text.get(..40).unwrap_or(&text)
                );
            }
        }
    }
    // A record that opens with no line number is no row.
    for record in [
        "",
        "x:1",
        ":1",
        "-1",
        "0:a",
        "01:a",
        "12",
        "12\n",
        "12 a",
        "99999999999999999999:a",
    ] {
        assert_eq!(numbered_row(record), None, "{record:?}");
    }
}

#[test]
fn outlines_use_one_gutter() {
    assert_eq!(
        outline_gutter("3 import x\n4\tfn a() {\n12}\nplain\n"),
        fixture_rows("3\timport x\n4\tfn a() {\n12\t}\nplain\n")
    );
    // A span gutter stays whole; a number before other text is a plain one.
    assert_eq!(
        outline_gutter("1-8\t# A\n5-9 fn b\n7-x\n"),
        fixture_rows("1-8\t# A\n5-9\tfn b\n7\t-x\n")
    );
    // Every outline row reads back through the shared outline reader.
    for record in outline_gutter("3 import x\n1-8\t# A\n7-x\n").lines() {
        assert!(span_row(record).is_some(), "{record:?}");
    }
}

#[test]
fn numbers_each_line_with_its_gutter_and_passes_markers_through() {
    assert_eq!(
        number_lines("a\nb\n", &[(4, 5)]),
        Some(fixture_rows("4\ta\n5\tb\n"))
    );
    assert_eq!(
        number_lines(
            "a\n... [lines 3-8 not requested] ...\nb\n",
            &[(2, 2), (9, 9)]
        ),
        Some(fixture_rows("2\ta\n--\n9\tb\n"))
    );
    // Last line without a trailing newline keeps that shape.
    assert_eq!(
        number_lines("x\ny", &[(10, 11)]),
        Some(fixture_rows("10\tx\n11\ty"))
    );
}

#[test]
fn rejects_content_that_does_not_map_onto_the_ranges() {
    assert_eq!(number_lines("a\nb\n", &[(4, 4)]), None);
    assert_eq!(number_lines("a\n", &[(0, 1)]), None);
    assert_eq!(number_lines("a\nb\nc\n", &[(1, 5)]), None);
    assert_eq!(number_lines("", &[(1, 1)]), None);
    assert_eq!(number_lines("a\n", &[]), None);
    // Byte windows are not source lines.
    assert_eq!(
        number_lines("xx\n... [3000 bytes omitted] ...\n", &[(1, 2)]),
        None
    );
}

#[test]
fn recognizes_numbered_content_only() {
    assert!(is_numbered(&fixture_rows("4\ta\n5\tb\n")));
    assert!(is_numbered(&fixture_rows("2\ta\n--\n9\tb\n")));
    assert!(is_numbered(&fixture_rows("7\t")));
    // A number skipped inside a window is an empty line left out.
    assert!(is_numbered(&fixture_rows("4\ta\n6\tb\n")));
    assert!(!is_numbered(&fixture_rows("6\ta\n4\tb\n")));
    assert!(!is_numbered("a\tb\n"));
    assert!(!is_numbered(&fixture_rows("0\ta\n")));
    assert!(!is_numbered(""));
    // A gap must skip at least one line, and gaps never stack.
    assert!(!is_numbered(&fixture_rows("2\ta\n--\n3\tb\n")));
    // A page cut at a gap still numbers: its edge markers drop.
    assert_eq!(
        number_lines(
            "... [lines 1-9 not requested] ...\nten\n... [lines 11-19 not requested] ...\ntwenty\n... [lines 21-29 not requested] ...\n",
            &[(10, 10), (20, 20)]
        ),
        Some(fixture_rows("10\tten\n--\n20\ttwenty\n"))
    );
    // The compact view skips the lines it drops: still a source gutter.
    let compact = |content: &str| gutter_numbered(&serde_json::json!({"content": content}));
    assert!(compact(&fixture_rows("4\ta\n9\tb\n--\n20\tc\n")));
    assert!(!compact(&fixture_rows("4\ta\n3\tb\n")));
    assert!(!compact("plain\n"));
    assert!(!is_numbered(&fixture_rows("2\ta\n--\n--\n9\tb\n")));
}

/// A grep map of single lines separates its windows with one `--` line
/// each; the numbers state every skipped span, so the returned lines and
/// ranges round-trip exactly.
#[test]
fn single_line_windows_use_one_gap_line_and_round_trip() {
    let ranges = [(3, 3), (10, 10), (20, 23), (40, 40), (50, 50)];
    let content = "c\n... [lines 4-9 not requested] ...\nj\n... [lines 11-19 not requested] ...\nt\nu\nv\nw\n... [lines 24-39 not requested] ...\nN\n... [lines 41-49 not requested] ...\nX\n";
    let numbered = number_lines(content, &ranges).expect("numbered");
    assert_eq!(
        numbered,
        fixture_rows("3\tc\n--\n10\tj\n--\n20\tt\n21\tu\n22\tv\n23\tw\n--\n40\tN\n--\n50\tX\n")
    );
    assert!(is_numbered(&numbered));
    let mut restored: Vec<(u64, u64)> = Vec::new();
    for record in numbered.lines() {
        let Some(NumberedRow { line, .. }) = numbered_row(record) else {
            continue;
        };
        match restored.last_mut() {
            Some((_, end)) if *end + 1 == line => *end = line,
            _ => restored.push((line, line)),
        }
    }
    assert_eq!(restored, ranges);
}

/// A localFetch grep map (single-line matchString windows) gets one
/// `--` line per gap between windows, and its numbers restore every line.
#[test]
fn local_fetch_single_line_windows_share_gap_markers_and_round_trip() {
    let mut local = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "path": "a.rs",
                        "content": "c\n... [lines 4-9 not requested] ...\nj\n... [lines 11-19 not requested] ...\nt\n",
                        "sourceLineRanges": [
                            {"line": 3, "endLine": 3},
                            {"line": 10, "endLine": 10},
                            {"line": 20, "endLine": 20}
                        ],
                        "matchedLines": [3, 10, 20]
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut local);
    let content = local["results"][0]["data"]["content"]
        .as_str()
        .expect("content");
    assert_eq!(content, fixture_rows("3\tc\n--\n10\tj\n--\n20\tt\n"));
    assert!(is_numbered(content));
    let lines = content
        .lines()
        .filter_map(numbered_row)
        .map(|row| row.line)
        .collect::<Vec<_>>();
    assert_eq!(lines, [3, 10, 20]);
}

/// The lines of a numbered page that its `selected` rows are, by the shared
/// reader, and every row's text.
fn marked_rows(content: &str) -> (Vec<u64>, Vec<&str>) {
    let rows: Vec<NumberedRow<'_>> = content
        .split_inclusive('\n')
        .filter(|record| *record != GAP)
        .map(|record| numbered_row(record).expect("a numbered row"))
        .collect();
    (
        rows.iter()
            .filter(|row| row.mark == Mark::Selected)
            .map(|row| row.line)
            .collect(),
        rows.iter().map(|row| row.text).collect(),
    )
}

/// A page's hit identity survives publication: its selected rows are
/// exactly its `matchedLines` and every other row a context row, so the
/// field the marks state is not repeated; text identical on a hit and a
/// context line stays told apart.
#[test]
fn numbered_file_pages_preserve_match_identity() {
    for tool in [ToolId::LocalFetch, ToolId::GhGetFileContent] {
        for matched in [vec![], vec![7u64], vec![7, 8]] {
            let mut page = json!({"results":[{"index":0,"data":{
                "content":"same\nsame\n", "sourceLineRanges":[{"line":7,"endLine":8}],
                "matchedLines":matched, "selectedMatchCount":2}}]});
            number_read_rows(tool, &mut page);
            let data = &page["results"][0]["data"];
            let (hits, texts) = marked_rows(data["content"].as_str().expect("content"));
            assert_eq!(hits, matched, "{tool:?}: {page}");
            assert_eq!(texts, ["same\n", "same\n"], "{tool:?}: {page}");
            assert!(data.get("matchedLines").is_none(), "{tool:?}: {page}");
        }
    }
    // A hit the page does not show as a row keeps the field: the marks
    // cannot state it.
    let mut data = read_row("a\nb\n", &[(7, 8)], &[8, 30]);
    number_read_row(&mut data);
    assert_eq!(data["matchedLines"], json!([8, 30]), "{data}");
    assert_eq!(
        marked_rows(data["content"].as_str().expect("content")).0,
        [8]
    );
}

#[test]
fn numbers_local_and_github_rows_and_drops_redundant_anchors() {
    let mut local = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "path": "a.rs",
                        "content": "x\ny\n",
                        "sourceLineRanges": [{"line": 7, "endLine": 8}],
                        "matchedLines": [7, 8]
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut local);
    // Every shown line a hit: the selected rows state `matchedLines`.
    assert_eq!(
        local["results"][0]["data"],
        json!({"path": "a.rs", "content": fixture_rows("7\tx\n8\ty\n")})
    );
    let mut window = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "content": "x\ny\n",
                        "sourceLineRanges": [{"line": 7, "endLine": 8}],
                        "matchedLines": [8]
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut window);
    assert_eq!(
        window["results"][0]["data"],
        json!({"content": fixture_rows("7-\tx\n8\ty\n")})
    );
    // Two windows: the gutter states the first, last and returned lines.
    let mut windows = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "content": "x\n... [lines 8-9 not requested] ...\ny\n",
                        "sourceLineRanges": [{"line": 7, "endLine": 7}, {"line": 10, "endLine": 10}],
                        "startLine": 7,
                        "endLine": 10,
                        "returnedLines": 3,
                        "totalLines": 12
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut windows);
    assert_eq!(
        windows["results"][0]["data"],
        json!({"content": fixture_rows("7\tx\n--\n10\ty\n"), "totalLines": 12})
    );
    let mut remote = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "owner": "o",
                        "repo": "r",
                        "path": "a.py",
                        "content": "x\n",
                        "sourceLineRanges": [{"line": 3, "endLine": 3}],
                        "startLine": 3,
                        "endLine": 3,
                        "returnedLines": 1
                    }
                },
                {
                    "index": 1,
                    "data": {
                        "path": "b.py",
                        "content": "def a\n",
                        "contentView": "symbols"
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::GhGetFileContent, &mut remote);
    assert_eq!(
        remote["results"][0]["data"],
        json!({"owner": "o", "repo": "r", "path": "a.py", "content": fixture_rows("3\tx\n")}),
        "the gutter states the window"
    );
    assert_eq!(
        remote["results"][1]["data"]["content"], "def a\n",
        "transformed views stay verbatim"
    );
    // A byte page that starts on a line start is numbered like a line page:
    // its offsets count the source text, never the gutters.
    let mut bytes = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "content": "x\n",
                        "sourceLineRanges": [{"line": 1, "endLine": 1}],
                        "pagination": {"unit": "bytes", "offset": 0, "length": 2, "hasMore": true}
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut bytes);
    let data = &bytes["results"][0]["data"];
    assert_eq!(data["content"], fixture_rows("1\tx\n"));
    assert_eq!(data["pagination"]["length"], 2, "{data}");
    assert!(data.get("sourceLineRanges").is_none(), "{data}");
    // Other tools are untouched.
    let mut other = local.clone();
    number_read_rows(ToolId::LocalSearch, &mut other);
    assert_eq!(other, local);
}

/// Every omission marker kind reads back as its span, so a classified
/// read whose selected chunks are not adjacent keeps its gutter.
#[test]
fn every_omission_marker_kind_keeps_the_gutter() {
    for why in [Omitted::NotRequested, Omitted::NotSelected] {
        assert_eq!(omission_span(&omission_marker(4, 4, why)), Some((4, 4)));
        assert_eq!(omission_span(&omission_marker(3, 8, why)), Some((3, 8)));
    }
    assert_eq!(omission_span("... [lines 3-8 not wanted] ...\n"), None);
    let content = format!(
        "x\n{}y\n",
        omission_marker(1153, 2538, Omitted::NotSelected)
    );
    let mut response = json!({"results":[{"data":{
        "content":content,
        "sourceLineRanges":[{"line":1152,"endLine":1152},{"line":2539,"endLine":2539}],
        "selection":{"status":"complete","selectedItems":2,"totalItems":3}
    }}]});
    number_read_rows(ToolId::LocalFetch, &mut response);
    assert_eq!(
        response["results"][0]["data"]["content"],
        fixture_rows("1152\tx\n--\n2539\ty\n")
    );
}

#[test]
fn ranked_read_numbers_backwards_source_windows_and_keeps_gap_markers() {
    let mut response = json_fixture(
        r#"{
            "results": [
                {
                    "data": {
                        "content": "late\n... [lines 8-9 not requested] ...\nearlier\n",
                        "sourceLineRanges": [{"line": 10, "endLine": 10}, {"line": 3, "endLine": 3}],
                        "selection": {"status": "complete", "selectedItems": 2, "totalItems": 2}
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut response);
    let data = &response["results"][0]["data"];
    assert_eq!(data["content"], fixture_rows("10\tlate\n--\n3\tearlier\n"));
}

/// A symbols outline states each declaration's span in its gutter (`N-M`),
/// so every page of it drops the window fields the gutter repeats, as a page
/// of single-line rows does: `returnedLines` is the gutter's row count on
/// every page, never on some.
#[test]
fn a_symbols_outline_page_states_its_lines_in_the_gutter_on_every_page() {
    for content in [
        fixture_rows(
            "10\tuse … (lines 10-14)\n18-25\tpub struct A {\n20\t    a: u8,\n27-41\timpl A {\n27-30\t    fn a() {}\n",
        ),
        fixture_rows("325\tmod tests;"),
    ] {
        let mut page = json!({"results":[{"index":0,"data":{
                "path":"a.rs","view":"symbols","content":content,"totalLines":325,
                "returnedLines":content.lines().count(),
                "pagination":{"unit":"lines","offset":0,"length":content.lines().count(),"total":43,"hasMore":true}}}]});
        number_read_rows(ToolId::LocalFetch, &mut page);
        let data = &page["results"][0]["data"];
        assert!(data.get("returnedLines").is_none(), "{data}");
        assert_eq!(data["content"], content, "the outline stays verbatim");
    }
    // A span that ends before it starts is no gutter.
    let mut broken = json_fixture(
        r#"{
            "results": [
                {
                    "index": 0,
                    "data": {
                        "view": "symbols",
                        "content": "9-3:fn a() {}\n",
                        "returnedLines": 1
                    }
                }
            ]
        }"#,
    );
    number_read_rows(ToolId::LocalFetch, &mut broken);
    assert_eq!(broken["results"][0]["data"]["returnedLines"], 1);
}

/// Only a span gutter (`N-M`) may start on the previous line: a repeated
/// plain number is a malformed view, not a numbered one.
#[test]
fn a_repeated_plain_line_number_is_no_gutter() {
    let mut repeated = json!({"results": [{"index": 0, "data": {
        "view": "compact",
        "content": fixture_rows("5\tfn a() {}\n5\tfn b() {}\n"),
        "returnedLines": 2
    }}]});
    number_read_rows(ToolId::LocalFetch, &mut repeated);
    assert_eq!(repeated["results"][0]["data"]["returnedLines"], 2);
    // A plain number after a span that starts on its line is no gutter either.
    let mut after_span = json!({"results": [{"index": 0, "data": {
        "view": "symbols",
        "content": fixture_rows("5-9\tfn a() {}\n5\tfn b() {}\n"),
        "returnedLines": 2
    }}]});
    number_read_rows(ToolId::LocalFetch, &mut after_span);
    assert_eq!(after_span["results"][0]["data"]["returnedLines"], 2);
}

/// The byte pages of a line too long for one page, as a reader states them:
/// `pieces` are the page texts, each `(text, first line, last line,
/// continuesLine)`.
fn byte_page(text: &str, first: u64, last: u64, continues: Option<u64>) -> Value {
    let mut data = json!({
        "content": text,
        "sourceLineRanges": [{"line": first, "endLine": last}],
        "returnedLines": last + 1 - first,
        "pagination": {"unit": "bytes", "offset": 0, "length": text.len(), "hasMore": true}
    });
    if let Some(line) = continues {
        data["continuesLine"] = json!(line);
    }
    data
}

/// What a reader rebuilds from one published page: each row without its
/// gutter, the first row as it is when the page continues a line.
fn source_text(data: &Value) -> String {
    let content = data["content"].as_str().expect("content");
    let continues = data.get("continuesLine").is_some();
    content
        .split_inclusive('\n')
        .enumerate()
        .map(|(at, row)| {
            if at == 0 && continues {
                row
            } else {
                numbered_row(row).expect("a gutter").text
            }
        })
        .collect()
}

/// G7: a walk over a line too long for one page keeps one format. Every row
/// that starts a source line carries its gutter, on byte pages as on line
/// pages; a page that opens inside the long line states the line it
/// continues and leaves that first row bare; and the rows without their
/// gutters, joined in page order, are the source.
#[test]
fn byte_pages_of_a_long_line_are_numbered_and_join_to_the_source() {
    let long = "w ".repeat(40);
    let (head, rest) = long.split_at(30);
    let (middle, tail) = rest.split_at(30);
    let pieces = [
        (format!("one\ntwo\n{head}"), 1, 3, None),
        (middle.to_owned(), 3, 3, Some(3)),
        (format!("{tail}\nfour\n"), 3, 4, Some(3)),
    ];
    let source: String = pieces.iter().map(|piece| piece.0.as_str()).collect();
    let mut rebuilt = String::new();
    for (text, first, last, continues) in &pieces {
        let mut data = byte_page(text, *first, *last, *continues);
        number_read_row(&mut data);
        let content = data["content"].as_str().expect("content");
        // The gutter replaces the window fields; the byte counts stand.
        for stated in ["sourceLineRanges", "startLine", "endLine", "returnedLines"] {
            assert!(data.get(stated).is_none(), "{stated}: {data}");
        }
        assert_eq!(data["pagination"]["length"], text.len(), "{data}");
        assert_eq!(
            data.get("continuesLine").and_then(Value::as_u64),
            *continues
        );
        // Each row names its line: by its gutter, or as the continued line.
        let rows: Vec<&str> = content.split_inclusive('\n').collect();
        assert_eq!(rows.len() as u64, last + 1 - first, "{content:?}");
        for (at, row) in rows.iter().enumerate() {
            let line = first + at as u64;
            if at == 0 && continues.is_some() {
                assert_eq!(*continues, Some(line));
                assert!(text.starts_with(row), "the piece is bare: {row:?}");
            } else {
                assert_eq!(numbered_row(row).map(|row| row.line), Some(line), "{row:?}");
            }
        }
        rebuilt.push_str(&source_text(&data));
    }
    assert_eq!(rebuilt, source);
}

/// A byte page that does not map onto its lines stays as the reader cut it,
/// beside the lines it states: match windows joined by byte-gap markers, or
/// a `continuesLine` that is not the page's first line.
#[test]
fn a_byte_page_that_does_not_map_onto_lines_stays_verbatim() {
    let windows = "aaa\n... [bytes 40-90 on later pages] ...\nbbb";
    for mut data in [
        byte_page(windows, 7, 7, Some(7)),
        byte_page(windows, 7, 7, None),
        byte_page("tail\nnext\n", 7, 8, Some(8)),
    ] {
        let before = data.clone();
        number_read_row(&mut data);
        assert_eq!(data, before);
    }
}

/// The source text of one numbered window as a reader rebuilds it: each kept
/// row's text at its number, and a skipped number inside the window an empty
/// line (`\n`): the rule that drops them states nothing else.
fn rebuild_windows(content: &str) -> Vec<(u64, String)> {
    let mut windows: Vec<(u64, String)> = Vec::new();
    let mut last: Option<u64> = None;
    for record in content.split_inclusive('\n') {
        if record == GAP {
            last = None;
            continue;
        }
        let NumberedRow { line, text, .. } = numbered_row(record).expect("a gutter");
        match last {
            Some(previous) => {
                assert!(line > previous, "rows in order: {content:?}");
                let window = &mut windows.last_mut().expect("open window").1;
                for _ in previous + 1..line {
                    window.push('\n');
                }
                window.push_str(text);
            }
            None => windows.push((line, text.to_owned())),
        }
        last = Some(line);
    }
    windows
}

/// A row as a line read states it, before numbering: `matched` its hit
/// lines, none for a read that selects its lines.
fn read_row(content: &str, ranges: &[(u64, u64)], matched: &[u64]) -> Value {
    let mut row = json!({
        "content": content,
        "sourceLineRanges": ranges
            .iter()
            .map(|(line, end)| json!({"line": line, "endLine": end}))
            .collect::<Vec<_>>(),
    });
    if !matched.is_empty() {
        row["matchedLines"] = json!(matched);
    }
    row
}

/// Empty lines inside a window are left out: the gutter's skipped numbers
/// state them. The window's first and last line, a matched line and a line of
/// whitespace stay, every kept row is byte-exact, and the window rebuilds.
#[test]
fn empty_lines_inside_a_window_are_left_out_and_rebuilt_from_the_numbers() {
    let mut data = read_row("a\n\nb\n\n\nc\n", &[(1, 6)], &[]);
    number_read_row(&mut data);
    assert_eq!(data["content"], fixture_rows("1\ta\n3\tb\n6\tc\n"));
    // The window's edges stay, even empty: a range of one blank line too.
    for (content, range, kept) in [
        ("\na\n\n", (4, 6), "4\t\n5\ta\n6\t\n"),
        ("\n", (9, 9), "9\t\n"),
        ("\n\n", (9, 10), "9\t\n10\t\n"),
    ] {
        let mut data = read_row(content, &[range], &[]);
        number_read_row(&mut data);
        assert_eq!(data["content"], fixture_rows(kept), "{content:?}");
    }
    // Whitespace is not empty; a CRLF blank line keeps its own ending.
    let mut data = read_row("a\n \n\t\n\r\nb\n", &[(1, 5)], &[]);
    number_read_row(&mut data);
    assert_eq!(
        data["content"],
        fixture_rows("1\ta\n2\t \n3\t\t\n4\t\r\n5\tb\n")
    );
    // A matched line stays.
    let mut data = read_row("a\n\n\nb\n", &[(1, 4)], &[3]);
    number_read_row(&mut data);
    assert_eq!(data["content"], fixture_rows("1-\ta\n3\t\n4-\tb\n"));
    // Its row states the hit: the marks carry `matchedLines`.
    assert_eq!(
        marked_rows(data["content"].as_str().expect("content")).0,
        [3]
    );
    assert!(data.get("matchedLines").is_none(), "{data}");
    // Each window keeps its own edges; `--` still separates windows.
    let mut data = read_row(
        "a\n\nb\n... [lines 4-9 not requested] ...\n\n\nc\n\n",
        &[(1, 3), (10, 13)],
        &[],
    );
    number_read_row(&mut data);
    assert_eq!(
        data["content"],
        fixture_rows("1\ta\n3\tb\n--\n10\t\n12\tc\n13\t\n")
    );
}

/// The rule never touches what is not a raw line window: a byte page and
/// views that carry their own gutter (where a skipped number is omitted
/// code) stay as their reader cut them.
#[test]
fn empty_lines_stay_in_byte_pages_and_gutter_views() {
    let mut bytes = read_row("a\n\nb\n", &[(1, 3)], &[]);
    bytes["pagination"] = json!({"unit": "bytes", "offset": 0, "length": 5, "hasMore": true});
    number_read_row(&mut bytes);
    assert_eq!(bytes["content"], fixture_rows("1\ta\n2\t\n3\tb\n"));
    for view in ["symbols", "compact"] {
        let content = fixture_rows("4\tfn a() {\n\n6\t}\n");
        let mut data = json!({"view": view, "content": content});
        number_read_row(&mut data);
        assert_eq!(data["content"], content, "{view}");
    }
}

/// Every window of every arrangement of empty and non-empty lines rebuilds
/// exactly from its kept rows and numbers, and the measure the pager sizes
/// rows with is the published text's.
#[test]
fn every_window_rebuilds_exactly_and_measures_as_published() {
    use octocode_engine::json_size::string_body_units;
    let kinds = ["\n", "x\n", " \n", "\r\n"];
    for len in 1..=6u32 {
        for code in 0..4usize.pow(len) {
            let lines: Vec<&str> = (0..len)
                .map(|at| kinds[code / 4usize.pow(at) % 4])
                .collect();
            let source: String = lines.concat();
            for matched in [vec![], vec![2u64]] {
                let mut data = read_row(&source, &[(1, u64::from(len))], &matched);
                let measured = measure_read_row(&data);
                number_read_row(&mut data);
                let content = data["content"].as_str().expect("numbered");
                assert_eq!(
                    measured.numbered_text_units,
                    Some(string_body_units(content)),
                    "{source:?}"
                );
                assert_eq!(
                    rebuild_windows(content),
                    [(1, source.clone())],
                    "{source:?}"
                );
                // Only empty interior lines that no match names are left out.
                let kept = content.split_inclusive('\n').count();
                let dropped = (1..lines.len().saturating_sub(1))
                    .filter(|&at| lines[at] == "\n" && !matched.contains(&(at as u64 + 1)))
                    .count();
                assert_eq!(kept + dropped, lines.len(), "{source:?} -> {content:?}");
            }
        }
    }
}

/// The outline a whole read over its page leads with rides beside its lines
/// ([`OUTLINE`]); publication places it ahead of them behind one `--` line,
/// and never publishes the key. The pager's measure of the row holds the
/// published row.
#[test]
fn an_outline_leads_the_numbered_lines_behind_one_gap() {
    let mut data = read_row("// a\n\nfn a() {\n}\n", &[(1, 4)], &[]);
    data[OUTLINE] = json!(fixture_rows("3-4\tfn a() {"));
    data["pagination"] = json!({"unit": "lines", "offset": 0, "length": 4});
    let measured = super::super::read_share::published_chars(&data).row;
    number_read_row(&mut data);
    assert_eq!(
        data["content"],
        fixture_rows("3-4\tfn a() {\n--\n1\t// a\n3\tfn a() {\n4\t}\n")
    );
    assert!(data.get(OUTLINE).is_none(), "{data}");
    let published = octocode_engine::json_size::utf16_units(&data).expect("measured");
    assert!(measured >= published, "{measured} < {published}");
}

/// A line read the reader marks CRLF ([`CRLF`]: every source line ends in
/// `\r\n`) shows each row without its `\r`, leaves a `\r\n` line alone out
/// inside a window as an empty one, never publishes the mark, and measures
/// as published; a byte page and an unmarked read keep every byte.
#[test]
fn a_crlf_read_shows_its_rows_without_the_carriage_return() {
    use octocode_engine::json_size::string_body_units;
    let mut data = read_row("a\r\n\r\nb\r\n\r\n", &[(1, 4)], &[]);
    data[CRLF] = json!(true);
    let measured = measure_read_row(&data);
    number_read_row(&mut data);
    let content = data["content"].as_str().expect("numbered");
    assert_eq!(content, fixture_rows("1\ta\n3\tb\n4\t\n"));
    assert_eq!(
        measured.numbered_text_units,
        Some(string_body_units(content))
    );
    assert!(data.get(CRLF).is_none(), "{data}");
    let mut plain = read_row("a\r\nb\r\n", &[(1, 2)], &[]);
    number_read_row(&mut plain);
    assert_eq!(plain["content"], fixture_rows("1\ta\r\n2\tb\r\n"));
    let mut bytes = read_row("a\r\nb\r\n", &[(1, 2)], &[]);
    bytes[CRLF] = json!(true);
    bytes["pagination"] = json!({"unit": "bytes", "offset": 0, "length": 6, "hasMore": true});
    number_read_row(&mut bytes);
    assert_eq!(bytes["content"], fixture_rows("1\ta\r\n2\tb\r\n"));
    assert!(bytes.get(CRLF).is_none(), "{bytes}");
}

/// A view that carries its own gutter marks its rows as a raw read does:
/// a compact read of a match with context states each hit as a selected
/// row and each other row as a context row, and drops the `matchedLines`
/// the marks state; the pager measures the row it publishes.
#[test]
fn a_gutter_view_marks_its_context_rows() {
    let mut data = json!({
        "view": "compact",
        "minified": true,
        "content": fixture_rows("4\tfn a() {\n5\tb();\n--\n9\t}\n"),
        "matchedLines": [5],
        "returnedLines": 3,
    });
    let measured = super::super::read_share::published_chars(&data).row;
    number_read_row(&mut data);
    assert_eq!(
        data["content"],
        fixture_rows("4-\tfn a() {\n5\tb();\n--\n9-\t}\n")
    );
    assert_eq!(
        marked_rows(data["content"].as_str().expect("content")).0,
        [5]
    );
    assert!(data.get("matchedLines").is_none(), "{data}");
    assert_eq!(
        measured,
        octocode_engine::json_size::utf16_units(&data).expect("measured")
    );
    // A hit the view does not show keeps the field beside the marks.
    let mut data = json!({
        "view": "compact",
        "content": fixture_rows("4\tfn a() {\n"),
        "matchedLines": [7],
    });
    number_read_row(&mut data);
    assert_eq!(data["content"], fixture_rows("4-\tfn a() {\n"));
    assert_eq!(data["matchedLines"], json!([7]));
}
