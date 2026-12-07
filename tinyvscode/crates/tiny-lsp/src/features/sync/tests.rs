use serde_json::json;

use super::*;

/// The UTF-16 offset of a protocol position in `units`, counted the way a server counts it:
/// lines end at `\n`, `\r\n` or a lone `\r`; a column past the line's end is its end.
fn offset(units: &[u16], position: Position) -> usize {
    let (cr, lf) = (u16::from(b'\r'), u16::from(b'\n'));
    let mut at = 0;
    let mut line = 0;
    while line < position.line {
        match units.get(at) {
            None => return units.len(),
            Some(&unit) if unit == lf => line += 1,
            Some(&unit) if unit == cr => {
                if units.get(at + 1) == Some(&lf) {
                    at += 1;
                }
                line += 1;
            }
            Some(_) => {}
        }
        at += 1;
    }
    let line_end = units[at..]
        .iter()
        .position(|&unit| unit == cr || unit == lf)
        .map_or(units.len(), |end| at + end);
    (at + position.character as usize).min(line_end)
}

/// Applies a range edit to `text` as a server does: in UTF-16 code units. A range that
/// splits a surrogate pair leaves invalid UTF-16 and fails here.
fn apply(text: &str, range: Range, replacement: &str) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let (start, end) = (offset(&units, range.start), offset(&units, range.end));
    assert!(start <= end, "range {range:?} runs backwards in {text:?}");
    let mut edited = units[..start].to_vec();
    edited.extend(replacement.encode_utf16());
    edited.extend_from_slice(&units[end..]);
    String::from_utf16(&edited).expect("the edit splits a surrogate pair")
}

#[test]
fn one_edit_turns_the_old_text_into_the_new_one_in_utf16() {
    let pairs = [
        // A multiline edit after a character outside the Basic Multilingual Plane.
        (
            "fn main() {\n    let s = \"😀😀\";\n    x\n}\n",
            "fn main() {\n    let s = \"😀é\n  y🎉\r\n z\";\n    x\n}\n",
        ),
        ("😀a😀", "😀b😀"),
        ("😀😀", "😀🎉😀"),
        // Common bytes inside a multi-byte character are not a boundary.
        ("a😀b", "a😁b"),
        ("é", "è"),
        ("x\r\ny", "x\ny"),
        ("x\ny", "x\r\ny"),
        ("x\r\ny", "x\r\n\r\ny"),
        ("a\rb", "a\r\nb"),
        ("a\r\nb", "a\rb"),
        ("line\r\n", "line\r\nnext\r\n"),
        ("", "new 😀\ntext"),
        ("all 😀\r\ngone", ""),
        ("same", "same"),
        ("abcabc", "abc"),
        ("aaa", "aaaa"),
        ("e\u{301}x", "e\u{301}\u{302}x"),
        ("a\u{10FFFF}\n\u{10FFFF}b", "a\n\u{10FFFF}\u{10FFFF}b"),
    ];
    for (old, new) in pairs {
        let (range, replacement) = edit_between(old, new);
        assert_eq!(apply(old, range, replacement), new, "{old:?} -> {new:?}");
    }
}

#[test]
fn the_edit_covers_only_what_changed() {
    let (range, replacement) =
        edit_between("let a = 1;\nlet 😀 = 2;\n", "let a = 1;\nlet 😀 = 3;\n");
    assert_eq!(
        (range, replacement),
        (
            Range {
                start: Position {
                    line: 1,
                    character: 9
                },
                end: Position {
                    line: 1,
                    character: 10
                },
            },
            "3"
        )
    );
    // An edit after `\r\n` never starts or ends between the `\r` and the `\n`.
    let (range, replacement) = edit_between("a\r\nb", "a\r\r\nb");
    assert_eq!(apply("a\r\nb", range, replacement), "a\r\r\nb");
    assert!(range.start.line == 0 && range.end.line <= 1);
}

#[test]
fn the_sync_options_follow_the_number_or_the_object() {
    let sync = |value| text_sync_of(Some(&value));
    let saving = |include_text| Some(SaveOptions { include_text });
    assert_eq!(text_sync_of(None), TextSync::default());
    assert_eq!(
        TextSync::default(),
        TextSync {
            open_close: true,
            change: ChangeKind::Full,
            save: saving(false)
        }
    );
    for (number, change) in [
        (0, ChangeKind::None),
        (1, ChangeKind::Full),
        (2, ChangeKind::Incremental),
    ] {
        assert_eq!(
            sync(json!(number)),
            TextSync {
                change,
                ..TextSync::default()
            }
        );
    }
    assert_eq!(sync(json!(9)), TextSync::default());
    assert_eq!(
        sync(json!({ "openClose": false, "change": 0, "save": false })),
        TextSync {
            open_close: false,
            change: ChangeKind::None,
            save: None
        }
    );
    assert_eq!(
        sync(json!({ "openClose": true, "change": 2, "save": { "includeText": true } })),
        TextSync {
            open_close: true,
            change: ChangeKind::Incremental,
            save: saving(true)
        }
    );
    assert_eq!(sync(json!({ "save": true })).save, saving(false));
    assert_eq!(sync(json!({ "save": {} })).save, saving(false));
    // Options left out keep the client's defaults.
    assert_eq!(sync(json!({})), TextSync::default());
}
