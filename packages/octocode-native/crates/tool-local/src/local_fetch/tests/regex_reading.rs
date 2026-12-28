//! A literal `matchString` entry no line holds as text, that holds regex
//! syntax: it reads as the regex it holds, and the read says so once.

use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;

fn read_with(
    file: &Path,
    fields: serde_json::Value,
    fallback: &RegexFallback,
    window: Option<usize>,
) -> LocalFetchResult {
    let paths = Paths(file.parent().expect("dir").to_path_buf());
    execute_local_fetch_with(
        &qj(file, fields),
        &paths,
        &Safe,
        &NeverCancel,
        (window, false),
        fallback,
    )
}

fn imports() -> (Fixture, PathBuf) {
    let root = Fixture::new();
    let file = root.0.join("index.ts");
    fs::write(
        &file,
        "import a from 'a';\nconst x = 1;\nimport { b } from 'b';\nlet y = 2;\nimport c from 'c';\n",
    )
    .expect("fixture");
    (root, file)
}

#[test]
fn an_entry_no_line_holds_as_text_reads_as_a_regex_and_says_so_once() {
    let (_root, file) = imports();
    let read = read_with(
        &file,
        serde_json::json!({"matchString": ["import.*from"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(read.status, ReadStatus::Success, "{read:?}");
    assert_eq!(read.matched_lines, vec![1, 3, 5], "{read:?}");
    let [warning] = read.warnings.as_slice() else {
        panic!("one warning: {read:?}")
    };
    assert!(warning.contains("\"import.*from\""), "{warning}");
    assert!(warning.contains("regex"), "{warning}");
    assert!(read.unmatched.is_empty(), "{read:?}");
}

#[test]
fn what_the_caller_sent_as_text_is_never_read_as_a_regex() {
    let (_root, file) = imports();
    let sent = read_with(
        &file,
        serde_json::json!({"matchString": ["import.*from"]}),
        &RegexFallback::Off,
        None,
    );
    assert_eq!(sent.selected_match_count, Some(0), "{sent:?}");
    assert!(sent.warnings.is_empty(), "{sent:?}");
}

#[test]
fn an_entry_with_a_line_that_holds_it_as_text_keeps_its_text_meaning() {
    let root = Fixture::new();
    let file = root.0.join("notes.txt");
    fs::write(&file, "a|b is a pipe\nplain a here\nfoo bar\n").expect("fixture");
    let read = read_with(
        &file,
        serde_json::json!({"matchString": ["a|b", "foo.*r"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(read.matched_lines, vec![1, 3], "{read:?}");
    let [warning] = read.warnings.as_slice() else {
        panic!("one warning: {read:?}")
    };
    assert!(warning.contains("\"foo.*r\""), "{warning}");
    assert!(!warning.contains("a|b"), "{warning}");
}

#[test]
fn an_entry_that_matches_nothing_either_way_stays_unmatched() {
    let (_root, file) = imports();
    for patterns in [
        serde_json::json!(["import", "zzz.*qqq"]),
        serde_json::json!(["x|(y"]),
    ] {
        let read = read_with(
            &file,
            serde_json::json!({"matchString": patterns}),
            &RegexFallback::Allowed,
            None,
        );
        assert!(
            read.warnings
                .iter()
                .all(|warning| !warning.contains("as a regex")),
            "{read:?}"
        );
    }
    let read = read_with(
        &file,
        serde_json::json!({"matchString": ["import", "zzz.*qqq"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(read.unmatched, vec!["zzz.*qqq".to_owned()], "{read:?}");
    let none = read_with(
        &file,
        serde_json::json!({"matchString": ["zzz.*qqq"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(none.selected_match_count, Some(0), "{none:?}");
}

#[test]
fn an_escaped_text_entry_is_listed_as_written_beside_a_regex_one() {
    let (_root, file) = imports();
    let read = read_with(
        &file,
        serde_json::json!({"matchString": ["const x", "{ b }", "zzz(1)", "imp.*'c'"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(read.unmatched, vec!["zzz(1)".to_owned()], "{read:?}");
}

#[test]
fn every_page_of_a_widened_read_agrees_with_the_regex_read() {
    let root = Fixture::new();
    let file = root.0.join("items.txt");
    let text: String = (1..=400).map(|n| format!("item {n}\n")).collect();
    fs::write(&file, text).expect("fixture");
    let pattern = r"item \d+5$";
    let hits = |read: &LocalFetchResult| -> Vec<usize> { read.matched_lines.clone() };
    let whole = read_with(
        &file,
        serde_json::json!({"matchString": [pattern], "regexEngine": "rust", "contextLines": {"before": 1, "after": 1}}),
        &RegexFallback::Off,
        None,
    );
    let mut expected = hits(&whole);
    let paths = Paths(root.0.clone());
    let first = read_with(
        &file,
        serde_json::json!({"matchString": [pattern], "contextLines": {"before": 1, "after": 1}}),
        &RegexFallback::Allowed,
        Some(600),
    );
    assert!(
        first.warnings.iter().any(|w| w.contains("as text")),
        "{first:?}"
    );
    let mut seen = hits(&first);
    let mut next = first.next.clone().and_then(|next| next.continue_window);
    let mut pages = 1;
    while let Some(call) = next {
        let page = execute_local_fetch(&call.query, &paths, &Safe, &NeverCancel, Some(600), false);
        assert!(
            page.warnings.iter().all(|w| !w.contains("as text")),
            "the warning is said once: {page:?}"
        );
        seen.extend(hits(&page));
        next = page.next.and_then(|next| next.continue_window);
        pages += 1;
        assert!(pages < 500, "the walk ends");
    }
    assert!(pages > 1, "the window pages the read");
    seen.sort_unstable();
    seen.dedup();
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(seen, expected);
}

#[test]
fn a_dot_between_characters_is_code_written_as_text_not_a_regex() {
    let root = Fixture::new();
    let file = root.0.join("names.txt");
    fs::write(&file, "user_name = 1\nconsoleXlog()\n").expect("fixture");
    for entry in ["user.name", "console.log", "(user).name"] {
        let read = read_with(
            &file,
            serde_json::json!({"matchString": [entry]}),
            &RegexFallback::Allowed,
            None,
        );
        assert_eq!(read.selected_match_count, Some(0), "{entry}: {read:?}");
        assert!(read.warnings.is_empty(), "{entry}: {read:?}");
    }
    let read = read_with(
        &file,
        serde_json::json!({"matchString": ["user.*name"]}),
        &RegexFallback::Allowed,
        None,
    );
    assert_eq!(read.matched_lines, vec![1], "{read:?}");
}

/// A source past the whole-file ceiling reads the same way: a literal entry
/// no line holds reads as its regex, an entry left as text is named as a miss,
/// and what was sent as text stays text.
#[test]
fn a_streamed_source_reads_an_entry_no_line_holds_as_a_regex() {
    let root = Fixture::new();
    let file = root.0.join("big.log");
    let limits = SmallSafe.limits();
    let lines = limits.whole_source / "filler\n".len() + 1_000;
    fs::write(
        &file,
        format!("{}line 42 done\nline x done\n", "filler\n".repeat(lines)),
    )
    .expect("fixture");
    let paths = Paths(root.0.clone());
    let read = |terms: serde_json::Value, fallback: &RegexFallback| {
        execute_local_fetch_with(
            &qj(&file, serde_json::json!({ "matchString": terms })),
            &paths,
            &SmallSafe,
            &NeverCancel,
            (None, false),
            fallback,
        )
    };
    let sent = serde_json::json!([r"line \d+ done", "absent"]);
    let found = read(sent.clone(), &RegexFallback::Allowed);
    assert_eq!(found.matched_lines, vec![lines + 1], "{found:?}");
    let said = found.warnings.join("\n");
    assert!(said.contains("reads as a regex"), "{said}");
    assert!(said.contains("\"absent\""), "{said}");
    let text = read(sent, &RegexFallback::Off);
    assert_eq!(text.selected_match_count, Some(0), "{text:?}");
    let miss = read(serde_json::json!([r"line \d{9}"]), &RegexFallback::Allowed);
    assert_eq!(miss.selected_match_count, Some(0), "{miss:?}");
    assert!(
        !miss.warnings.join("\n").contains("as a regex here"),
        "{miss:?}"
    );
}
