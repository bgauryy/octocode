//! The indentation a snippet's lines share is not listed.
use super::*;

fn listed(text: &str, context: usize) -> Vec<String> {
    let window = Window {
        before: context,
        after: context,
    };
    match scan(
        text.as_bytes(),
        "a.txt",
        &["needle".into()],
        "",
        window,
        &Passthrough,
    ) {
        FileHits::Lines { lines, .. } => lines,
        other => panic!("hit: {other:?}"),
    }
}

/// Each run of consecutive lines drops what all of it shares, whatever the
/// file's other runs hold; what a line has beyond that stays.
#[test]
fn each_snippet_drops_the_indentation_its_lines_share() {
    let text =
        "        if a {\n            needle  x \n        }\n0\n1\n2\n    b\n  needle\n    c\n";
    assert_eq!(
        listed(text, 1),
        [
            "1-if a {",
            "2:    needle  x ",
            "3-}",
            "7-  b",
            "8:needle",
            "9-  c"
        ]
    );
}

/// A line listed alone shares its indentation with nothing; adjacent hits
/// are one snippet even without context.
#[test]
fn a_lone_line_drops_its_indentation_and_adjacent_hits_are_one_snippet() {
    let text = "\t\tneedle 1\nx\n  needle 2\n    needle 3\n";
    assert_eq!(
        listed(text, 0),
        ["1:needle 1", "3:needle 2", "4:  needle 3"]
    );
}

/// Tabs and spaces are different text: only an identical prefix is shared.
#[test]
fn mixed_tabs_and_spaces_share_only_an_identical_prefix() {
    assert_eq!(
        listed("\t  a\n\t\tneedle\n\t  b\n", 1),
        ["1-  a", "2:\tneedle", "3-  b"]
    );
    assert_eq!(listed("    a\n\tneedle\n", 1), ["1-    a", "2:\tneedle"]);
}

/// A blank line has no indentation to compare: it holds back no trim, and
/// loses only the shared text it has itself.
#[test]
fn blank_lines_do_not_hold_the_indentation() {
    assert_eq!(
        listed("    a\n\n    needle\n  \n      \n    b\n", 3),
        ["1-a", "2-", "3:needle", "4-", "5-  ", "6-b"]
    );
}

/// Windows of a long line state columns of the source line, and start
/// anywhere in it: a snippet holding one is listed as the source has it.
#[test]
fn a_snippet_with_a_windowed_line_keeps_its_indentation() {
    let long = format!("    needle{}", " x".repeat(4000));
    let lines = listed(&format!("    a\n{long}\n    b\n"), 1);
    assert_eq!(lines.first().map(String::as_str), Some("1-    a"));
    assert_eq!(lines.last().map(String::as_str), Some("3-    b"));
    assert!(lines[1].starts_with("2:    needle"), "{}", lines[1]);
    assert!(lines[1].ends_with(" (col 5)"), "{}", lines[1]);
}

/// Redaction is counted against the source line, not its listed text.
#[test]
fn a_redacted_line_loses_only_its_indentation() {
    let secret = format!("ghp_{}", "Zq7".repeat(12));
    let hits = scan(
        format!("    const needle = \"{secret}\";\n").as_bytes(),
        "a.js",
        &["needle".into()],
        "",
        Window::default(),
        &octocode_runtime_base::security::ContentSecurity::new(),
    );
    let FileHits::Lines {
        lines, redacted, ..
    } = hits
    else {
        panic!("hit");
    };
    assert!(lines[0].starts_with("1:const needle = "), "{lines:?}");
    assert!(!lines[0].contains(&secret), "{lines:?}");
    assert_eq!(redacted, 1);
}
