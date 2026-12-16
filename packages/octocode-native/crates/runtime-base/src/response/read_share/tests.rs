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

#[test]
fn published_chars_matches_full_materialization_across_numbering_shapes() {
    fn reference_published_chars(row: &Value) -> Published {
        let mut staged = json!({"results":[{"index":0,"data":row}]});
        crate::response::notices::place(&mut staged, "results");
        let data = &mut staged["results"][0]["data"];
        crate::response::numbered::number_read_row(data);
        crate::response::pages::publish_rows(&mut staged);
        let data = &mut staged["results"][0]["data"];
        as_cursors(data);
        let walk = extract_linear_walk_chars(data);
        Published {
            row: utf16_units(data).unwrap_or(0) + walk,
            text: data["content"].as_str().map_or(0, string_body_units),
        }
    }

    let cases = [
        json!({
            "path": "a.rs",
            "content": "alpha\nbeta 😀\tgamma\n",
            "sourceLineRanges": [{"startLine": 10, "endLine": 11}],
            "startLine": 10,
            "endLine": 11,
            "returnedLines": 2
        }),
        json!({
            "path": "b.rs",
            "content": "first\nsecond\n... [5 lines omitted] ...\nten\n",
            "sourceLineRanges": [
                {"startLine": 1, "endLine": 2},
                {"startLine": 8, "endLine": 8}
            ],
            "startLine": 1,
            "endLine": 8,
            "returnedLines": 3
        }),
        json!({
            "path": "c.rs",
            "content": "tail of line 5\nline six\n",
            "sourceLineRanges": [{"startLine": 5, "endLine": 6}],
            "partial": {"continuedLine": 5},
            "next": {"nextPage": {"tool": "localFetch", "args": {"queries": [{"path": "c.rs"}]}}}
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
        // The outline a whole read over its page leads with: publication
        // places it in `content`, ahead of the lines behind one gap line.
        {
            let mut row = json!({
                "path": "f.rs",
                "content": "fn a() {\n}\n",
                "sourceLineRanges": [{"startLine": 3, "endLine": 4}],
                "totalLines": 4,
                "pagination": {"unit": "lines", "offset": 0, "length": 2}
            });
            row[crate::response::numbered::OUTLINE] = json!("3-4\tfn a() {");
            row
        },
    ];

    for case in cases {
        let fast = published_chars(&case);
        let slow = reference_published_chars(&case);
        assert_eq!(fast.row, slow.row, "row chars mismatch for {case}");
        assert_eq!(fast.text, slow.text, "text chars mismatch for {case}");
    }
}
