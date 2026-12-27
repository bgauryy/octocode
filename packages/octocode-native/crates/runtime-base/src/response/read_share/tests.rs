use super::*;
#[test]
fn every_row_receives_a_positive_share_and_numbering_counts_utf16() {
    for rows in [1, 3, 20] {
        for budget in [1, 500, 20000] {
            assert!(row_window(ToolId::LocalFetch, budget, rows) > 0);
        }
    }
    // Each line counts as the one writer publishes it, gutter and all.
    let mut row = String::new();
    crate::response::numbered::push_numbered(&mut row, 1, "😀\n");
    assert_eq!(
        text_chars("😀\n", 1),
        octocode_engine::json_size::string_body_units(&row)
    );
}

fn filled(chars: usize, open: bool) -> Filled {
    Filled { chars, open }
}

/// A row that finishes under its share leaves the rest of the room to the
/// rows still reading, split evenly among them.
#[test]
fn finished_rows_leave_their_unused_share_to_the_rows_still_reading() {
    let (room, share) = (9_000, 3_000);
    let rows = [filled(600, false), filled(2_990, true), filled(2_980, true)];
    assert_eq!(widened(room, share, &rows), Some((room - 600) / 2));
    let rows = [filled(600, false), filled(400, false), filled(2_990, true)];
    assert_eq!(widened(room, share, &rows), Some(room - 1_000));
}

/// Water stops rising once no row still reading would gain: every row
/// finished, every row still reads at an even share, or a settled row that
/// cannot be cut (one wide line) already takes more than its share.
#[test]
fn the_fill_ends_when_no_row_still_reading_would_gain() {
    let (room, share) = (9_000, 3_000);
    assert_eq!(
        widened(room, share, &[filled(600, false), filled(900, false)]),
        None
    );
    assert_eq!(
        widened(
            room,
            share,
            &[
                filled(2_990, true),
                filled(2_990, true),
                filled(2_990, true)
            ]
        ),
        None
    );
    assert_eq!(
        widened(room, share, &[filled(7_000, false), filled(2_990, true)]),
        None
    );
    assert_eq!(widened(room, share, &[]), None);
}

/// Exactly the source rows whose re-read sends nothing fill the page
/// together (localFetch, and ghGetFileContent at its resolved commit); a
/// judged row is never read again, and a row reads on only while its own
/// walk continues.
#[test]
fn only_unjudged_source_rows_read_again_for_free_fill_together() {
    for tool in ToolId::ALL {
        assert_eq!(
            fill_together(tool),
            tool.reads_source() && tool.rereads_free(),
            "{tool}"
        );
    }
    assert!(fill_together(ToolId::LocalFetch));
    assert!(fill_together(ToolId::GhGetFileContent));
    assert!(reads_on(
        &json!({"next": {"nextPage": {"tool": "localFetch"}}})
    ));
    assert!(!reads_on(
        &json!({"next": {"read": {"tool": "localFetch"}}})
    ));
    assert!(!reads_on(&json!({"content": "1\n"})));
}

/// A source read is sized as the stage settles it, whatever its reader
/// hands over: numbered windows, a line continued from the page before, text
/// that carries its own gutter, no ranges, matched lines, an outline to lead
/// with.
#[test]
fn a_source_read_is_sized_as_the_stage_settles_it() {
    let cases = [
        json!({
            "path": "a.rs",
            "content": "alpha\nbeta 😀\tgamma\n",
            "sourceLineRanges": [{"line": 10, "endLine": 11}],
            "startLine": 10,
            "endLine": 11,
            "returnedLines": 2
        }),
        json!({
            "path": "b.rs",
            "content": "first\nsecond\n... [5 lines omitted] ...\nten\n",
            "sourceLineRanges": [
                {"line": 1, "endLine": 2},
                {"line": 8, "endLine": 8}
            ],
            "startLine": 1,
            "endLine": 8,
            "returnedLines": 3
        }),
        json!({
            "path": "c.rs",
            "content": "tail of line 5\nline six\n",
            "sourceLineRanges": [{"line": 5, "endLine": 6}],
            "continuesLine": 5
        }),
        json!({
            "path": "d.rs",
            "content": "1\talready numbered\n2\tsecond\n",
            "startLine": 1,
            "endLine": 2,
            "returnedLines": 2
        }),
        json!({
            "path": "e.rs",
            "content": "plain without ranges\n",
            "totalLines": 1
        }),
        // Hits among context lines, then hits that are every line shown.
        json!({
            "path": "g.rs",
            "content": "before\nhit\nafter\n",
            "sourceLineRanges": [{"line": 7, "endLine": 9}],
            "matchedLines": [8],
            "totalLines": 20
        }),
        json!({
            "path": "h.rs",
            "content": "hit one\n... [3 lines omitted] ...\nhit two\n",
            "sourceLineRanges": [
                {"line": 2, "endLine": 2},
                {"line": 6, "endLine": 6}
            ],
            "matchedLines": [2, 6],
            "totalLines": 20
        }),
        // The outline a whole read over its page leads with: publication
        // places it in `content`, ahead of the lines behind one gap line.
        {
            let mut row = json!({
                "path": "f.rs",
                "content": "fn a() {\n}\n",
                "sourceLineRanges": [{"line": 3, "endLine": 4}],
                "totalLines": 4,
                "pagination": {"unit": "lines", "offset": 0, "length": 2}
            });
            row[crate::response::numbered::OUTLINE] = json!("3-4\tfn a() {");
            row
        },
    ];

    for case in cases {
        let served = crate::test_support::staged_response(ToolId::LocalFetch, vec![case.clone()]);
        let data = &served["results"][0]["data"];
        assert!(data.get("errorCode").is_none(), "{data}");
        assert_eq!(
            published_chars(&case),
            Published {
                row: utf16_units(data).expect("size"),
                text: data["content"].as_str().map_or(0, string_body_units),
            },
            "{data}"
        );
    }
}

/// A row is sized as the stage settles it: every step of the shared shape
/// (guidance kept or dropped, notices placed, lines numbered, page blocks
/// published, repeats stated once) counts the same on both sides.
#[test]
fn a_row_is_sized_as_the_stage_settles_it() {
    let cases = [
        (
            ToolId::LocalFetch,
            json!({
                "path": "a.rs",
                "content": "alpha\nbeta 😀\tgamma\n",
                "sourceLineRanges": [{"line": 10, "endLine": 11}],
                "startLine": 10,
                "endLine": 11,
                "returnedLines": 2,
                "totalLines": 40,
                "notices": ["The file changed while it was read."]
            }),
        ),
        (
            ToolId::GhSearchRepo,
            json!({
                "repositories": [{"owner": "o", "repo": "r", "stars": 3}],
                "hints": ["An answer keeps no hint."],
                "pagination": {
                    "offset": 0, "length": 1, "total": 9,
                    "countScope": "loaded", "hasMore": true
                }
            }),
        ),
        (
            ToolId::GhSearchCode,
            json!({
                "files": [
                    {"owner": "o", "repo": "r", "path": "a.rs", "matches": ["1:x"]},
                    {"owner": "o", "repo": "r", "path": "b.rs", "matches": ["2:x"]}
                ],
                "isPartial": false
            }),
        ),
        (
            ToolId::GhStructure,
            json!({"status": "empty", "hints": ["Widen the path."], "files": []}),
        ),
    ];
    for (tool, row) in cases {
        let served = crate::test_support::staged_response(tool, vec![row.clone()]);
        let data = &served["results"][0]["data"];
        assert!(data.get("errorCode").is_none(), "{tool:?}: {data}");
        assert_ne!(data, &row, "{tool:?}: the stage shapes this row");
        assert_eq!(
            published_row_chars(tool, &row),
            utf16_units(data).expect("size"),
            "{tool:?}: {data}"
        );
    }
}
