//! Window packing: patch windows end at file or line boundaries and walk every file losslessly.
use super::*;
use octocode_test_support::json_fixture;

/// The page budget is not split evenly across files. Small patches
/// arrive whole, a patch larger than the window continues inside the same
/// file, and the call count is the stream length over the window.
#[test]
fn commit_patches_pack_whole_files_and_continue_inside_a_large_one() {
    // Distinct patches: identical ones are delivered once.
    let small = |i: usize| format!("{i:03}{}", "s".repeat(297));
    let mut files = (0..29)
        .map(|i| file(&format!("small{i}.rs"), &small(i)))
        .collect::<Vec<_>>();
    files.insert(3, file("big.rs", &"b".repeat(35_000)));
    let first = shape_patch_page(files.clone(), &window(json!({})));
    // The first three small files arrive whole, not as 266-char slices.
    for row in &first.rows[..3] {
        assert_eq!(row["patch"].as_str().map(str::len), Some(300), "{row}");
        assert!(row.get("patchPagination").is_none(), "{row}");
    }
    // Text that escapes to itself: a char is one response char, beside the
    // header of each row the window shows.
    let window_chars = window_units(None);
    let headers = files[..4].iter().map(header).sum::<usize>();
    let big = &first.rows[3];
    assert_eq!(big["patchPagination"]["offset"], 0);
    assert_eq!(
        big["patchPagination"]["length"],
        window_chars - 900 - headers
    );
    assert_eq!(first.cursor, Some(window_chars - headers));
    // Files not reached yet ride the continuation, not placeholder rows.
    assert_eq!(first.rows.len(), 4);
    assert_eq!(first.unfinished.len(), 27);

    let second = shape_patch_page(
        files.clone(),
        &window(json!({"offset":window_chars - headers})),
    );
    // Completed files are not re-emitted; the big patch continues in place.
    assert_eq!(second.rows.len(), 1);
    assert_eq!(second.rows[0]["filename"], "big.rs");
    assert_eq!(
        second.rows[0]["patchPagination"]["offset"],
        window_chars - 900 - headers
    );

    let total: usize = 29 * 300 + 35_000 + files.iter().map(header).sum::<usize>();
    let (calls, patches, _) = follow_commit_page(&files, None);
    // Windows end at whole files, so the walk takes at most one call
    // more than the stream over the window.
    assert!(calls <= total.div_ceil(window_chars) + 1, "{calls}");
    assert_eq!(patches["big.rs"], "b".repeat(35_000));
    for i in 0..29 {
        assert_eq!(patches[&format!("small{i}.rs")], small(i));
    }
}

#[test]
fn single_file_and_three_hundred_file_commits_stay_lossless() {
    let one = vec![file("only.rs", &"x".repeat(20_000))];
    let (calls, patches, _) = follow_commit_page(&one, None);
    assert_eq!(
        calls,
        20_000usize.div_ceil(window_units(None) - header(&one[0]))
    );
    assert_eq!(patches["only.rs"], "x".repeat(20_000));

    let many = (0..300)
        .map(|i| file(&format!("f{i}.rs"), &format!("+{i}\n")))
        .collect::<Vec<_>>();
    // A window holds every row, header and text, at the page they take.
    let rows = many
        .iter()
        .map(|f| header(f) + units(f["patch"].as_str().unwrap_or_default()))
        .sum::<usize>();
    let page = shape_patch_page(many.clone(), &with_window(window(json!({})), rows));
    assert_eq!(page.rows.len(), 300);
    assert!(page.unfinished.is_empty());
    assert!(page.cursor.is_none());
    let (calls, patches, _) = follow_commit_page(&many, Some(rows / 4));
    assert!(calls > 1);
    for (i, source) in many.iter().enumerate() {
        assert_eq!(
            patches[&format!("f{i}.rs")],
            source["patch"].as_str().unwrap_or("")
        );
    }
}

#[test]
fn windows_end_at_a_file_boundary_unless_one_file_overflows() {
    let files = vec![file("a.rs", "AB"), file("b.rs", "CDEF"), file("c.rs", "G")];
    // Four chars of text beside one row's header.
    let one_row = header(&files[0]) + 4;
    let query = |offset: usize| with_window(window(json!({"offset":offset})), one_row);
    let shown = |page: &PatchPage| {
        page.rows
            .iter()
            .map(|row| row["patch"].as_str().unwrap_or("").to_owned())
            .collect::<Vec<_>>()
    };
    // a.rs fits; b.rs does not fit the rest of the window, so it starts
    // on the next call instead of being cut.
    let first = shape_patch_page(files.clone(), &query(0));
    assert_eq!(shown(&first), ["AB"]);
    assert_eq!(first.unfinished, ["b.rs", "c.rs"]);
    assert_eq!(first.cursor, Some(2));
    let second = shape_patch_page(files, &query(2));
    assert_eq!(shown(&second), ["CDEF"]);
    assert_eq!(second.cursor, Some(6));
    // A first file larger than the window is cut at the window end.
    let big = vec![file("big.rs", "abcdefgh"), file("c.rs", "G")];
    let cut = shape_patch_page(
        big.clone(),
        &with_window(window(json!({})), header(&big[0]) + 4),
    );
    assert_eq!(shown(&cut), ["abcd"]);
    assert_eq!(cut.unfinished, ["big.rs", "c.rs"]);
    assert_eq!(cut.cursor, Some(4));
    // A file no window holds whole starts at once after the whole ones.
    let early = vec![file("a.rs", "AB"), file("big.rs", &"abcdefgh".repeat(20))];
    let both = header(&early[0]) + header(&early[1]) + 4;
    let started = shape_patch_page(early, &with_window(window(json!({})), both));
    assert_eq!(shown(&started), ["AB", "ab"]);
    assert_eq!(started.unfinished, ["big.rs"]);
    assert_eq!(started.cursor, Some(4));
}

/// A patch cut inside a file ends at the last line end the window holds,
/// so no window splits a diff line; a window with no line end in it is
/// cut at its end.
#[test]
fn a_cut_patch_ends_at_a_line_boundary() {
    let lines = vec![file("a.rs", "+one\n+two\n+three\n")];
    // Twelve response chars of text beside the row's header: `\n` escapes
    // to two.
    let twelve = header(&lines[0]) + 12;
    let four = header(&lines[0]) + 4;
    let page = shape_patch_page(lines.clone(), &with_window(window(json!({})), twelve));
    assert_eq!(page.rows[0]["patch"], "+one\n+two\n");
    assert_eq!(page.cursor, Some(10));
    let rest = shape_patch_page(
        lines,
        &with_window(window(json_fixture(r#"{"offset": 10}"#)), twelve),
    );
    assert_eq!(rest.rows[0]["patch"], "+three\n");
    assert_eq!(rest.cursor, None);
    let long = shape_patch_page(
        vec![file("a.rs", "abcdefgh")],
        &with_window(window(json!({})), four),
    );
    assert_eq!(long.cursor, Some(4));
}

/// A whole-file boundary that fills under 3/4 of the window does
/// not end it; the window packs on into the next file up to its last
/// line end, and the next window resumes there.
#[test]
fn history_b_windows_pack_past_a_low_file_boundary_at_a_line_end() {
    let line = format!("+a{}\n", "x".repeat(7));
    let lines = |tag: &str, count: usize| format!("+{tag}{}\n", "x".repeat(7)).repeat(count);
    let window_units = window_units(None);
    // Two files of 2/3 of the default window each: the boundary fills 2/3.
    let count = window_units * 2 / 3 / units(&line);
    let files = vec![
        file("a.rs", &lines("a", count)),
        file("b.rs", &lines("b", count)),
    ];
    let a_chars = lines("a", count).len();
    let stream = format!("{}{}", lines("a", count), lines("b", count));
    let first = shape_patch_page(files.clone(), &window(json!({})));
    let cursor = first.cursor.expect("b.rs continues");
    assert!(cursor > a_chars, "packed past the boundary: {cursor}");
    let taken = units(&stream[..cursor]);
    assert!(taken * 4 >= window_units * 3, "{taken}");
    assert!(taken <= window_units, "{taken}");
    let b = &first.rows[1];
    let text = b["patch"].as_str().expect("b patch");
    assert!(text.ends_with('\n'), "cut at a line end");
    assert_eq!(b["patchPagination"]["hasMore"], true);
    let (calls, patches, _) = follow_commit_page(&files, None);
    assert_eq!(calls, 2);
    assert_eq!(patches["a.rs"], lines("a", count));
    assert_eq!(patches["b.rs"], lines("b", count));
    // A next file with no line end in reach keeps the boundary.
    let flat = vec![
        file("a.rs", &"a".repeat(a_chars)),
        file("b.rs", &"b".repeat(a_chars)),
    ];
    let page = shape_patch_page(flat, &window(json!({})));
    assert_eq!(page.cursor, Some(a_chars));
}

/// A packed walk over many mid-size patches is lossless (no gap,
/// no repeat), every window but the last is at least 3/4 full, and the
/// call count is within one of the stream it serves over the window.
#[test]
fn history_b_packed_walk_is_lossless_and_fills_its_windows() {
    let files = (0..40)
        .map(|i| {
            file(
                &format!("f{i}.rs"),
                &format!("+line {i} of the patch\n").repeat(150 + (i * 37) % 400),
            )
        })
        .collect::<Vec<_>>();
    let total = files
        .iter()
        .map(|f| header(f) + f["patch"].as_str().map_or(0, units))
        .sum::<usize>();
    let headers = files
        .iter()
        .map(|f| {
            (
                f["filename"].as_str().unwrap_or_default().to_owned(),
                header(f),
            )
        })
        .collect::<HashMap<_, _>>();
    let window_units = window_units(None);
    let mut offset = 0usize;
    let mut read = HashMap::<String, String>::new();
    let mut calls = 0;
    let mut served = 0;
    loop {
        calls += 1;
        assert!(calls < 100, "cursor did not advance");
        let page = shape_patch_page(files.clone(), &window(json!({"offset":offset})));
        // The rows the window shows, each header beside its text.
        let mut taken = 0;
        for row in &page.rows {
            let name = str_at(row, "/filename").unwrap_or("").to_owned();
            taken += headers[&name] + units(row["patch"].as_str().unwrap_or(""));
            let have = read.entry(name).or_default();
            let at = row["patchPagination"]["offset"].as_u64().unwrap_or(0);
            assert_eq!(at as usize, have.chars().count(), "gap or repeat: {row}");
            have.push_str(row["patch"].as_str().unwrap_or(""));
        }
        assert!(taken <= window_units, "{taken}");
        served += taken;
        match page.cursor {
            Some(next) => {
                assert!(taken * 4 >= window_units * 3, "{taken}");
                offset = next;
            }
            None => break,
        }
    }
    // Within one call of the stream the walk serves over the window: every
    // patch's text once, and each row's header on every page it is on (a
    // file a window cuts states its header again on the next page).
    assert!(served >= total, "{served} < {total}");
    assert!(calls <= served.div_ceil(window_units) + 1, "{calls}");
    for source in &files {
        let name = source["filename"].as_str().unwrap_or("");
        assert_eq!(read.get(name).map(String::as_str), source["patch"].as_str());
    }
}

/// A patch with no line end in reach is cut inside a line, yet never inside
/// a redaction marker (indivisible evidence): a walk delivers every file
/// once, and no window shows half a marker, whichever character its edge
/// falls on.
#[test]
fn a_window_cut_inside_a_line_never_splits_a_redaction_marker() {
    let marker = "[REDACTED-GITHUBTOKENS]";
    let period = 40 + marker.chars().count();
    for padding in 0..period {
        let patch = format!(
            "{}{}",
            "a".repeat(padding),
            format!("{}{marker}", "b".repeat(40)).repeat(2_000 / period * 8)
        );
        let files = vec![file("one-line.rs", &patch)];
        let mut offset = 0usize;
        let mut read = String::new();
        for call in 0.. {
            assert!(call < 100, "padding {padding}: cursor did not advance");
            let page = shape_patch_page(files.clone(), &window(json!({"offset":offset})));
            for row in &page.rows {
                let text = row["patch"].as_str().unwrap_or("");
                assert!(
                    text.rfind("[REDACTED")
                        .map(|open| text[open..].contains(']'))
                        != Some(false),
                    "padding {padding}: a window ends inside a marker: ...{}",
                    &text[text.len().saturating_sub(30)..]
                );
                assert!(
                    text.find(']')
                        .is_none_or(|close| text.find('[').is_some_and(|open| open < close)),
                    "padding {padding}: a window starts inside a marker: {}...",
                    &text[..text.len().min(30)]
                );
                read.push_str(text);
            }
            match page.cursor {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(read, patch, "padding {padding}: not delivered exactly once");
    }
}
