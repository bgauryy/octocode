use super::*;

fn at(line: u32, character: u32) -> Position {
    Position { line, character }
}

#[test]
fn positions_round_trip_over_ascii_emoji_cjk_combining_and_crlf() {
    // (text, char index, expected position)
    let cases: &[(&str, usize, Position)] = &[
        ("abc\ndef", 0, at(0, 0)),
        ("abc\ndef", 3, at(0, 3)),
        ("abc\ndef", 4, at(1, 0)),
        ("abc\ndef", 6, at(1, 2)),
        // 😀 is one char and two UTF-16 units.
        ("a😀b", 1, at(0, 1)),
        ("a😀b", 2, at(0, 3)),
        ("a😀b", 3, at(0, 4)),
        // CJK: one unit each.
        ("日本語\nx", 2, at(0, 2)),
        ("日本語\nx", 4, at(1, 0)),
        // `e` + combining acute: two chars, two units.
        ("e\u{301}x", 2, at(0, 2)),
        // CRLF: the `\r` is not a column.
        ("ab\r\ncd", 2, at(0, 2)),
        ("ab\r\ncd", 4, at(1, 0)),
        ("ab\r\ncd", 5, at(1, 1)),
    ];
    for &(text, index, expected) in cases {
        assert_eq!(position_of(text, index), expected, "{text:?} @ {index}");
        assert_eq!(
            char_index_of(text, expected),
            index,
            "{text:?} @ {expected:?}"
        );
    }
}

#[test]
fn positions_clamp_and_round_inside_surrogate_pairs() {
    // Between `\r` and `\n` is the end of the line.
    assert_eq!(position_of("ab\r\ncd", 3), at(0, 2));
    // Past the end: the end of the text.
    assert_eq!(position_of("ab\ncd", 99), at(1, 2));
    assert_eq!(position_of("", 3), at(0, 0));
    // A line past the end is the end of the text.
    assert_eq!(char_index_of("ab\ncd", at(7, 0)), 5);
    // A column past the line's end is the line's end (before `\r\n` or `\n`).
    assert_eq!(char_index_of("ab\r\ncd", at(0, 9)), 2);
    assert_eq!(char_index_of("ab\ncd", at(0, 9)), 2);
    assert_eq!(char_index_of("ab\ncd", at(1, 9)), 5);
    // Column 2 is inside 😀 (units 1..3): the char's start.
    assert_eq!(char_index_of("a😀b", at(0, 2)), 1);
    // A lone `\r` ends a line too (LSP 3.17: `\n`, `\r\n` or `\r`).
    assert_eq!(position_of("a\rb", 2), at(1, 0));
    assert_eq!(position_of("a\rb", 3), at(1, 1));
    assert_eq!(char_index_of("a\rb", at(1, 1)), 3);
    assert_eq!(
        char_index_of("a\rb", at(0, 2)),
        1,
        "a column past `a` ends at the `\r`"
    );
    assert_eq!(position_of("a\r\rb", 3), at(2, 0));
    assert_eq!(char_index_of("a\r\rb", at(2, 0)), 3);
    assert_eq!(char_index_of("a\r\nb\rc", at(2, 0)), 5);
}
