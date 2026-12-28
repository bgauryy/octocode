//! `matchString` patch views: matching hunks, side numbering, context widening, hit counts and locators.
use super::*;
use octocode_test_support::json_fixture;

fn match_patch(
    patch: &str,
    pattern: &str,
    context: usize,
    head: Option<&[String]>,
) -> Option<super::super::hunks::HunkMatch> {
    let request = patch_request(json!({"matchString":[pattern]}));
    super::super::hunks::matching_hunks(
        patch,
        request.matcher.as_deref().expect("matcher"),
        (context, context),
        head,
    )
}

/// `matchString` narrows a patch to the matching lines plus context, numbered,
/// under the diff's own hunk header; a path-only match keeps the whole patch.
#[test]
fn match_string_patch_view_keeps_only_match_patch() {
    let body = (1..=20)
        .map(|n| format!(" line {n}\r\n"))
        .collect::<String>();
    let patch = format!(
        "@@ -1,22 +1,22 @@ fn main\r\n{body}-old Needle\r\n+new needle\r\n{body}@@ -80,3 +80,3 @@\n x\n-y\n+z"
    );
    let view = match_patch(&patch, "needle", 3, None)
        .expect("a line matches")
        .text;
    assert_eq!(
        view,
        "@@ -1,22 +1,22 @@ fn main\r\n18  line 18\r\n19  line 19\r\n20  line 20\r\n21 -old Needle\r\n21 +new needle\r\n22  line 1\r\n23  line 2\r\n24  line 3\r\n"
    );
    assert!(match_patch(&patch, "absent", 3, None).is_none());
    // contextLines 0: only the hit lines, under their hunk's header.
    assert_eq!(
        match_patch(&patch, "needle", 0, None)
            .map(|found| found.text)
            .as_deref(),
        Some("@@ -1,22 +1,22 @@ fn main\r\n21 -old Needle\r\n21 +new needle\r\n")
    );
    // A generated one-line diff keeps only the text around each hit.
    let long = format!(
        "@@ -1 +1 @@\n+{}PointerEvent{}\r\n",
        "a".repeat(1_000),
        "b".repeat(1_000)
    );
    let clipped = match_patch(&long, "pointerevent", 3, None)
        .expect("hit")
        .text;
    assert_eq!(
        clipped,
        format!(
            "@@ -1 +1 @@\n1 +{}PointerEvent{}\r\n",
            "a".repeat(1_000),
            "b".repeat(1_000)
        )
    );
    let query = patch_request(json_fixture(
        r#"{
            "matchString": ["needle"],
            "contextLines": {"before": 3, "after": 3}
        }"#,
    ));
    let page = shape_patch_page(vec![file("src/a.rs", &patch)], &query);
    assert_eq!(page.rows[0]["patch"], view);
    assert_eq!(page.rows[0]["fullPatchChars"], patch.chars().count());
}

/// A hunk's header prints once, however many runs hit it: a second run of the
/// same hunk follows a `--` line, and a later hunk keeps its own header. The
/// hit locators count the separator as a line of the view.
#[test]
fn a_hunk_prints_its_header_once_and_runs_in_it_are_separated() {
    let patch = "@@ -1,12 +1,12 @@ fn f\n a\n-one hit\n+one needle\n c\n d\n e\n f\n g\n h\n-two\n+two needle\n k\n@@ -40,2 +40,2 @@ fn g\n x\n+three needle\n";
    let found = match_patch(patch, "needle", 0, None).expect("hits");
    assert_eq!(
        found.text.trim_end(),
        "@@ -1,12 +1,12 @@ fn f\n2 +one needle\n--\n9 +two needle\n@@ -40,2 +40,2 @@ fn g\n41 +three needle"
    );
    let lines = found.text.lines().collect::<Vec<_>>();
    assert!(
        found
            .hit_lines
            .iter()
            .all(|at| lines[*at].contains("needle")),
        "{lines:?} {:?}",
        found.hit_lines
    );
}

/// A run of one side's lines numbers each on its own side, as the whole
/// numbered patch does: an addition at its new line, a deletion at its old
/// line, in a whole-file delete or add too; the header stays the hunk's.
#[test]
fn a_one_sided_run_numbers_each_line_on_its_own_side() {
    let patch = "@@ -8,6 +8,7 @@ fn f\n a\n b\n c\n+x\n+needle add\n d\n-needle gone\n e\n";
    let view = |patch: &str, needle: &str| match_patch(patch, needle, 0, None).expect("hit").text;
    assert_eq!(
        view(patch, "needle add"),
        "@@ -8,6 +8,7 @@ fn f\n12 +needle add\n"
    );
    assert_eq!(
        view(patch, "needle gone"),
        "@@ -8,6 +8,7 @@ fn f\n12 -needle gone\n"
    );
    let deleted = "@@ -1,3 +0,0 @@\n-one\n-needle\n-three\n";
    assert_eq!(view(deleted, "needle"), "@@ -1,3 +0,0 @@\n2 -needle\n");
    let added = "@@ -0,0 +1,2 @@\n+one\n+needle\n";
    assert_eq!(view(added, "needle"), "@@ -0,0 +1,2 @@\n2 +needle\n");
}

/// Every patch view numbers its new side: kept and added lines carry
/// their new-file line, removed lines their old-file line; `\ No newline`
/// markers and headers (and their enclosing-symbol heading) stay verbatim,
/// and dropping the gutter (digits and one space) restores the raw patch.
#[test]
fn patches_number_the_new_side_and_keep_hunk_headers() {
    let patch = "@@ -84,4 +84,4 @@ cfg_io_util! {\n \n-    old\r\n+    new\r\n     const X: usize = 1;\n@@ -1 +0,0 @@\n-gone\n\\ No newline at end of file\n@@ -0,0 +7,2 @@ impl A\n+a\n+b";
    let numbered = number_patch(patch);
    assert_eq!(
        numbered,
        "@@ -84,4 +84,4 @@ cfg_io_util! {\n84  \n85 -    old\r\n85 +    new\r\n86      const X: usize = 1;\n@@ -1 +0,0 @@\n1 -gone\n\\ No newline at end of file\n@@ -0,0 +7,2 @@ impl A\n7 +a\n8 +b"
    );
    let raw = numbered
        .split_inclusive('\n')
        .map(|line| match line.split_once(' ') {
            Some((number, text))
                if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                text
            }
            _ => line,
        })
        .collect::<String>();
    assert_eq!(raw, patch);
    // Not a hunk stream (a line-filtered `+N:` view, empty): unchanged.
    assert_eq!(number_patch("+3: x"), "+3: x");
    assert_eq!(number_patch(""), "");
}

/// The gutter is the line's number and one space, a character a published
/// page never escapes: numbering adds exactly the digits and the space to
/// each numbered line of the escaped patch, and a `\ No newline` marker,
/// which no number goes with, stays as GitHub sent it.
#[test]
fn the_patch_gutter_costs_its_digits_and_one_unescaped_space() {
    let patch = "@@ -84,4 +84,4 @@ cfg_io_util! {\n \n-    old \"q\"\t\r\n+    new\r\n     const X: usize = 1;\n@@ -1 +0,0 @@\n-gone\n\\ No newline at end of file\n@@ -0,0 +7,2 @@ impl A\n+a\n+b";
    let numbered = number_patch(patch);
    let escaped = |text: &str| serde_json::to_string(text).expect("json").chars().count();
    let mut gutters = 0;
    for (line, raw) in numbered.lines().zip(patch.lines()) {
        if line.starts_with("@@") || raw.starts_with('\\') {
            assert_eq!(line, raw, "headers and markers stay verbatim");
            continue;
        }
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        assert!(digits > 0, "{line:?} opens with its number");
        assert_eq!(
            &line[digits..digits + 1],
            " ",
            "{line:?}: one space after the number"
        );
        assert_eq!(&line[digits + 1..], raw, "{line:?} then the raw line");
        gutters += digits + 1;
    }
    assert_eq!(escaped(&numbered), escaped(patch) + gutters);
}

/// A hunk with GitHub's 3 context lines around a hit at line 53 of a
/// 100-line file.
fn hunk_at_53() -> (String, Vec<String>) {
    let patch = "@@ -50,7 +50,7 @@ fn f\n line 50\n line 51\n line 52\n-old 53\n+new needle 53\n line 54\n line 55\n line 56\n".to_owned();
    let head = (1..=100)
        .map(|n| {
            if n == 53 {
                "new needle 53".to_owned()
            } else {
                format!("line {n}")
            }
        })
        .collect();
    (patch, head)
}

/// contextLines past the hunk's own context: with the head text the run
/// reaches into the unchanged lines around the hunk (new and old line
/// numbers kept), so 3 and 10 no longer read the same lines.
#[test]
fn match_context_past_the_hunk_widens_from_the_head_text() {
    let (patch, head) = hunk_at_53();
    let found = match_patch(&patch, "needle", 10, Some(&head)).expect("hit");
    assert!(found.clipped.is_empty());
    assert!(
        found
            .text
            .starts_with("@@ -50,7 +50,7 @@ fn f\n44  line 44\n"),
        "{}",
        found.text
    );
    assert!(found.text.ends_with("63  line 63\n"), "{}", found.text);
    assert!(found.text.contains("53 -old 53\n53 +new needle 53\n"));
    let narrow = match_patch(&patch, "needle", 3, Some(&head)).expect("hit");
    assert_ne!(narrow.text, found.text);
    // A head that disagrees with the diff is not this diff's head.
    let mut stale = head.clone();
    stale[52] = "something else".into();
    let fallback = match_patch(&patch, "needle", 10, Some(&stale)).expect("hit");
    assert_eq!(fallback.clipped, [(43, 63)]);
}

/// GitHub ends a patch without a final newline: context widened from
/// the head text past the last hunk starts on its own line, so every
/// later line keeps its number (byte-exact numbered view).
#[test]
fn head_context_after_the_last_hunk_keeps_line_boundaries() {
    let (patch, head) = hunk_at_53();
    let patch = patch.trim_end_matches('\n');
    let found = match_patch(patch, "needle", 6, Some(&head)).expect("hit");
    assert_eq!(
        found.text,
        "@@ -50,7 +50,7 @@ fn f\n48  line 48\n49  line 49\n50  line 50\n51  line 51\n52  line 52\n53 -old 53\n53 +new needle 53\n54  line 54\n55  line 55\n56  line 56\n57  line 57\n58  line 58\n59  line 59\n"
    );
}

/// Without the head text, a run the hunk cuts short is never silently
/// clipped: it names the new-side window it wanted, and the page flags
/// the file and lists it for `next.expandContext`.
#[test]
fn match_context_past_the_hunk_without_head_text_is_flagged() {
    let (patch, _) = hunk_at_53();
    let found = match_patch(&patch, "needle", 10, None).expect("hit");
    assert_eq!(found.clipped, [(43, 63)]);
    let request = patch_request(json_fixture(r#"{"matchString": ["needle"]}"#));
    assert!(head_text_needed(
        &patch,
        request.matcher.as_deref().expect("matcher"),
        (10, 10)
    ));
    assert!(!head_text_needed(
        &patch,
        request.matcher.as_deref().expect("matcher"),
        (3, 3)
    ));
    let query = patch_request(json_fixture(
        r#"{
            "matchString": ["needle"],
            "contextLines": {"before": 10, "after": 10}
        }"#,
    ));
    let page = shape_patch_page(vec![file("src/a.rs", &patch)], &query);
    assert_eq!(page.rows[0]["contextClipped"], true, "{:?}", page.rows);
    assert_eq!(page.clipped, vec![("src/a.rs".to_owned(), vec![(43, 63)])]);
    let mut sources = HeadSources::default();
    sources.insert("src/a.rs".into(), Some(hunk_at_53().1));
    let widened = HistoryItemRequest {
        head_sources: Some(std::sync::Arc::new(sources)),
        ..query
    };
    let page = shape_patch_page(vec![file("src/a.rs", &patch)], &widened);
    assert!(page.clipped.is_empty());
    assert!(page.rows[0].get("contextClipped").is_none());
}

#[test]
fn context_ranges_past_the_read_limit_preserve_every_requested_window() {
    // Two more clipped windows than one read's `ranges` holds.
    let hunks =
        octocode_runtime_base::contracts::query_limits::gh_get_file_content::RANGES_MAX_ITEMS + 2;
    let patch = (0..hunks)
        .map(|index| {
            let line = 50 + index * 100;
            format!("@@ -{line},3 +{line},3 @@\n before\n-old\n+needle-{index}\n after\n")
        })
        .collect::<String>();
    let found = match_patch(&patch, "needle", 10, None).expect("all hunks match");
    // Each hit sits on new line 51 + 100·index, with 10 lines of context.
    assert_eq!(found.clipped, [(41, 61 + (hunks - 1) * 100)]);
    for index in 0..hunks {
        assert!(found.text.contains(&format!("+needle-{index}\n")));
    }
}

/// `matchString` keeps the contract's default context lines
/// (`limits.defaultReadContextLines`) around each hit and pages every hit
/// file of the PR at once, not 30 per call.
#[test]
fn match_string_defaults_to_the_contract_context_and_one_page_of_hit_files() {
    assert_eq!(
        match_context(&patch_request(json_fixture(r#"{"matchString": ["miri"]}"#))),
        (
            octocode_runtime_base::id::DEFAULT_READ_CONTEXT_LINES,
            octocode_runtime_base::id::DEFAULT_READ_CONTEXT_LINES
        )
    );
    let patch = "@@ -1,3 +1,3 @@\n a\n-old miri\n+new miri\n b\n";
    let query = patch_request(json_fixture(r#"{"matchString": ["miri"]}"#));
    let view = history_patch_view(patch, "a.rs", &query);
    let lines = octocode_runtime_base::id::DEFAULT_READ_CONTEXT_LINES;
    let stated = patch_request(
        json!({"matchString":["miri"],"contextLines":{"before":lines,"after":lines}}),
    );
    let stated = history_patch_view(patch, "a.rs", &stated);
    assert_eq!(
        (view.text.as_str(), view.narrowed, view.clipped.len()),
        (stated.text.as_str(), stated.narrowed, stated.clipped.len())
    );
    let hits_only = patch_request(json_fixture(
        r#"{
            "matchString": ["miri"],
            "contextLines": {"before": 0, "after": 0}
        }"#,
    ));
    let hits = history_patch_view(patch, "a.rs", &hits_only);
    assert_eq!(
        (hits.text.as_str(), hits.narrowed, hits.clipped.len()),
        ("@@ -1,3 +1,3 @@\n2 -old miri\n2 +new miri\n", true, 0)
    );
    assert_eq!(
        file_page_size(&query, true),
        crate::gh_get_history_item::window::MAX_FILE_BATCHES * MAX_PER_PAGE
    );
    let explicit = patch_request(json_fixture(r#"{"matchString": ["miri"], "pageSize": 5}"#));
    assert_eq!(file_page_size(&explicit, true), 5);
}

/// A `matchString` file row counts its file's hits (`matchCount`) on the
/// window that starts its patch, even when that window is cut: a reader of
/// page 1 knows how many hits the walk holds. A row the needle matched by
/// path only carries none, and a window that continues a file states none.
#[test]
fn history_b_match_string_rows_count_the_files_hits_where_the_patch_starts() {
    let patch =
        "@@ -1,9 +1,9 @@ fn f\n a\n-old needle\n+new needle\n b\n c\n d\n e\n f\n+NEEDLE again\n";
    let query = patch_request(json_fixture(
        r#"{
            "matchString": ["needle"],
            "contextLines": {"before": 1, "after": 1}
        }"#,
    ));
    let page = shape_patch_page(
        vec![
            file("hit.rs", patch),
            file("needle_path.rs", "@@ -1 +1 @@\n-x\n+y\n"),
        ],
        &query,
    );
    assert_eq!(page.rows[0]["matchCount"], 3, "{}", page.rows[0]);
    assert!(page.rows[1].get("matchCount").is_none(), "{}", page.rows[1]);
    let shown = |offset: usize| {
        let query = with_budget(
            patch_request(
                json!({"matchString":["needle"],"contextLines":{"before":1,"after":1},"offset":offset}),
            ),
            75,
        );
        let page = shape_patch_page(vec![file("hit.rs", patch)], &query);
        (page.rows[0].get("matchCount").cloned(), page.cursor)
    };
    let (first, cursor) = shown(0);
    assert_eq!(
        first,
        Some(json!(3)),
        "the cut first window states every hit"
    );
    let mut offset = cursor;
    assert!(offset.is_some(), "the first window is cut");
    while let Some(at) = offset {
        let (count, next) = shown(at);
        assert_eq!(count, None, "a continuing window restates no count");
        offset = next;
    }
}

/// A long patch line keeps every keyword window at the keyword itself,
/// whatever lowercasing does to the bytes before it: `İ` (+1 byte) and `ẞ`
/// (−1) cancel to an equal length yet shift every offset, a lone `İ` or
/// `ẞ` changes the length, and combining marks, a final `Σ` and emoji ride
/// along. No window is dropped or moved.
#[test]
fn matching_long_unicode_lines_keeps_every_character() {
    let line = format!(
        "+İéxẞ {} NeedleOne {} 👩‍👩‍👧\n",
        "x".repeat(1_000),
        "y".repeat(1_000)
    );
    let patch = format!("@@ -0,0 +1,1 @@\n{line}");
    let found = match_patch(&patch, "needleone", 0, None).expect("hit");
    assert!(found.text.ends_with(&line));
    assert!(!found.text.contains("[…"));
}

/// Three hunks of a 60-line file and the file at the change's head: hits
/// in an addition, a removal and an addition, the last two hunks close
/// enough that widened context joins them.
fn three_hunks() -> (String, Vec<String>) {
    let patch = concat!(
        "@@ -10,6 +10,8 @@ fn a\n line 10\n line 11\n line 12\n+needle one\n+added two\n line 15\n line 16\n line 17\n",
        "@@ -30,8 +32,7 @@ fn b\n line 32\n line 33\n line 34\n-needle removed\n-other removed\n+replacement\n line 36\n line 37\n line 38\n",
        "@@ -42,6 +43,7 @@ fn c\n line 43\n line 44\n line 45\n+needle three\n line 47\n line 48\n line 49"
    )
    .to_owned();
    let head = (1..=60)
        .map(|n| match n {
            13 => "needle one".to_owned(),
            14 => "added two".to_owned(),
            35 => "replacement".to_owned(),
            46 => "needle three".to_owned(),
            _ => format!("line {n}"),
        })
        .collect();
    (patch, head)
}

/// A `matchString` window never alters the diff's evidence: each hunk
/// header it shows is the source hunk's own header, verbatim (never one
/// recomputed for the window), every diff line sits under its own hunk's
/// header with the number the full numbered patch gives it, and every
/// context line is the source's or the head file's line at that number.
/// The window itself is the run of line numbers shown. Holds with and
/// without head text (pull requests widen from it; commits and compares
/// read the hunks alone), at any context.
#[test]
fn match_windows_keep_the_source_hunk_headers_verbatim() {
    let (patch, head) = three_hunks();
    let numbered = number_patch(&patch);
    let mut header_of = std::collections::HashMap::new();
    let mut current = "";
    for line in numbered.lines() {
        if line.starts_with("@@") {
            current = line;
        } else {
            header_of.insert(line, current);
        }
    }
    for with_head in [false, true] {
        for (before, after) in [(0, 0), (1, 1), (3, 6), (10, 10)] {
            let mut query = patch_request(json!({
                "matchString":["needle"],"contextLines":{"before":before,"after":after}
            }));
            if with_head {
                let mut sources = HeadSources::default();
                sources.insert("a.rs".into(), Some(head.clone()));
                query.head_sources = Some(std::sync::Arc::new(sources));
            }
            let view = history_patch_view(&patch, "a.rs", &query);
            let case = format!("head {with_head}, context {before}/{after}:\n{}", view.text);
            assert!(view.narrowed, "{case}");
            assert!(view.text.starts_with("@@"), "{case}");
            let mut under = "";
            for line in view.text.lines() {
                if line.starts_with("@@") {
                    assert!(header_of.values().any(|header| *header == line), "{case}");
                    under = line;
                    continue;
                }
                let (number, text) = line.split_once(' ').expect("numbered line");
                if text.starts_with(['+', '-']) || header_of.contains_key(line) {
                    assert_eq!(header_of.get(line), Some(&under), "{line:?} in {case}");
                } else {
                    // Context the hunks do not hold: the head file's line.
                    assert!(with_head, "{line:?} in {case}");
                    let number = number.parse::<usize>().expect("line number");
                    assert_eq!(
                        text.strip_prefix(' '),
                        Some(head[number - 1].as_str()),
                        "{case}"
                    );
                }
            }
            for hit in ["+needle one", "-needle removed", "+needle three"] {
                assert!(view.text.contains(hit), "{hit} in {case}");
            }
        }
    }
}

/// A body hit must not swallow a second hit in another hunk's heading.
/// A heading and a body hit in the same hunk count once each without
/// widening the body beyond the requested lines.
#[test]
fn mixed_header_and_body_matches_keep_every_hit_exactly_once() {
    let patch = "@@ -1 +1 @@ fn old_api\n-old\n+new\n@@ -8 +8 @@ fn unrelated\n-unused\n+other\n@@ -15 +15 @@ fn new_api\n-previous\n+call()\n";
    let query = patch_request(
        json!({"matchString":["old_api","new_api","call()"],"regexEngine":"literal"}),
    );
    let view = history_patch_view(patch, "a.rs", &query);
    assert_eq!(
        view.text,
        "@@ -1 +1 @@ fn old_api\n1 -old\n1 +new\n@@ -15 +15 @@ fn new_api\n15 +call()\n"
    );
    let hits = view
        .hits
        .iter()
        .map(|&at| view.text[at..].lines().next().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        hits,
        [
            "@@ -1 +1 @@ fn old_api",
            "@@ -15 +15 @@ fn new_api",
            "15 +call()"
        ]
    );
}

/// Context reaching back past a matching heading keeps the entire
/// requested window, including unchanged lines from the head.
#[test]
fn widened_body_match_reaches_past_an_earlier_header_hit() {
    let (patch, head) = three_hunks();
    let mut query = patch_request(json!({
        "matchString":["fn b","needle three"],
        "contextLines":{"before":20}
    }));
    let mut sources = HeadSources::default();
    sources.insert("a.rs".into(), Some(head));
    query.head_sources = Some(std::sync::Arc::new(sources));
    let view = history_patch_view(&patch, "a.rs", &query);
    assert!(view.text.contains("31  line 31"), "{}", view.text);
    assert_eq!(view.text.matches("fn b").count(), 1);
    assert_eq!(view.hits.len(), 2);
}

/// A file kept only for a hit in a hunk header's function context shows the
/// hunks whose header holds it, each header a counted hit, and states the
/// whole patch's size; a hunk whose header does not hold it is left out.
#[test]
fn a_header_only_hit_shows_only_the_hunks_whose_header_holds_it() {
    let patch = "@@ -40,2 +40,2 @@ import {\n keep\n-x\n+y\n@@ -90,2 +90,2 @@ export class Server {\n stay\n-a\n+b\n";
    let query = patch_request(json_fixture(r#"{"matchString": ["import"]}"#));
    let view = history_patch_view(patch, "a.rs", &query);
    assert!(
        view.text.contains("@@ -40,2 +40,2 @@ import {"),
        "{}",
        view.text
    );
    assert!(view.text.contains("+y"), "{}", view.text);
    assert!(!view.text.contains("export class Server"), "{}", view.text);
    assert!(!view.text.contains("+b"), "{}", view.text);
    assert!(
        view.narrowed,
        "a narrowed view states the whole patch's size"
    );
    assert_eq!(view.hits.len(), 1, "{}", view.text);
    // A literal in every header keeps the whole patch, unnarrowed.
    let every = patch_request(json_fixture(r#"{"matchString": ["@@"]}"#));
    let whole = history_patch_view(patch, "a.rs", &every);
    assert!(whole.text.contains("export class Server"), "{}", whole.text);
}

/// A literal `matchString` that holds regex syntax and matches no line as
/// text reads as a regex, as on a file read: `^\+` keeps only added lines,
/// and the read says so. Naming `regexEngine` keeps the text reading.
#[test]
fn a_regex_shaped_match_string_that_matches_no_text_reads_as_a_regex() {
    let patch = "@@ -1,4 +1,4 @@\n a\n-gone\n+new\n+newer\n b\n";
    let view = match_patch(patch, r"^\+", 0, None)
        .expect("regex fallback")
        .text;
    assert_eq!(view, "@@ -1,4 +1,4 @@\n2 +new\n3 +newer\n");
    let request = patch_request(json!({"matchString":[r"^\+"]}));
    let matcher = request.matcher.as_deref().expect("matcher");
    assert!(matcher.matches("+new"));
    let warnings = matcher.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(r"^\\+"), "{warnings:?}");
    let literal = patch_request(json!({"matchString":[r"^\+"],"regexEngine":"literal"}));
    let literal = literal.matcher.as_deref().expect("matcher");
    assert!(!literal.matches("+new"));
    assert!(literal.warnings().is_empty());
}

#[test]
fn repeated_match_views_keep_each_files_coverage() {
    let query = patch_request(json!({"matchString":["needle"]}));
    let patch = "@@ -1 +1 @@\n-before\n+needle\n";
    let other = format!("{patch}@@ -50 +50 @@\n-old\n+new\n");
    let page = shape_patch_page([file("a", patch), file("b", &other)], &query);
    assert_eq!(page.rows[1]["samePatchAs"], "a");
    assert_eq!(page.rows[1]["fullPatchChars"], other.chars().count());
    assert_eq!(page.rows[1]["matchCount"], 1);
}
