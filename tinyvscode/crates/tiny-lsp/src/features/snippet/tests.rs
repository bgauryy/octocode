use super::*;

#[test]
fn snippets_reduce_to_plain_text_with_the_first_tab_stop() {
    let cases: &[(&str, &str, Option<usize>)] = &[
        ("plain", "plain", None),
        ("foo($0)", "foo()", Some(4)),
        ("foo(${1:x}, ${2:y})$0", "foo(x, y)", Some(4)),
        ("${1:outer ${2:inner}}", "outer inner", Some(0)),
        ("${1|one,two|}!", "one!", Some(0)),
        ("a$1b${2}c", "abc", Some(1)),
        ("cost: \\$5 \\} \\\\", "cost: $5 } \\", None),
        ("${0:end}", "end", Some(0)),
        ("x$0y$1", "xy", Some(2)),
        (
            "$TM_FILENAME ${NAME:dflt} ${UNKNOWN}",
            " dflt UNKNOWN",
            None,
        ),
        // Known variables have no value here: empty, or their default.
        (
            "[$TM_SELECTED_TEXT|${CLIPBOARD}|${CURRENT_YEAR:2026}|$UUID]",
            "[||2026|]",
            None,
        ),
        // Unknown ones stay as their name (the snippet grammar's rule).
        ("$NOT_A_VARIABLE x", "NOT_A_VARIABLE x", None),
        // A choice that never closes is kept as written, and is no tab stop.
        ("${1|a,b", "${1|a,b", None),
        ("x ${2|one,two}", "x ${2|one,two}", None),
        ("${1/(.*)/${1:/upcase}/g}z", "z", Some(0)),
        ("lone $ and ${ and \\n", "lone $ and ${ and \\n", None),
        ("${1:unclosed", "unclosed", Some(0)),
        ("😀$0", "😀", Some(1)),
        ("${1|a\\,b,c|}", "a,b", Some(0)),
    ];
    for &(snippet, text, caret) in cases {
        assert_eq!(
            strip_snippet(snippet),
            (text.to_owned(), caret),
            "{snippet:?}"
        );
    }
}
