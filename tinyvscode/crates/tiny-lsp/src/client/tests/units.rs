//! Pure parts of the client: command lines, URIs, framing and answer parsing.

use std::fmt::Write as _;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::client::reader::diagnostics_of;
use crate::client::requests::location_of;
use crate::client::transport::{Frame, MAX_HEADER_LINE_BYTES, MAX_HEADERS, read_frame};
use crate::client::{Location, join_command, path_of, split_command, uri};
use crate::features::utf16_column;

#[test]
fn command_lines_split_with_quotes_and_round_trip() {
    let split = |line: &str| split_command(line).unwrap();
    assert_eq!(
        split("  pyright-langserver   --stdio "),
        ["pyright-langserver", "--stdio"]
    );
    assert_eq!(
        split("'/my dir/ls' --a=\"b c\" d\\ e ''"),
        ["/my dir/ls", "--a=b c", "d e", ""]
    );
    assert_eq!(split(r#""say \"hi\" \\ \n""#), [r#"say "hi" \ \n"#]);
    assert_eq!(
        split(r"C:\tools\x.exe --stdio"),
        [r"C:\tools\x.exe", "--stdio"]
    );
    assert!(split_command("'open").is_err() && split_command("\"open").is_err());
    assert!(split("").is_empty());
    for words in [
        vec!["/a b/c d/server", "--stdio"],
        vec!["env", "GEM_PATH=/x y/gems", "/x y/gems/bin/ruby-lsp"],
        vec!["it's", "a \"quote\"", "back\\slash", "", "\ttab"],
    ] {
        assert_eq!(
            split(&join_command(&words)),
            words,
            "{}",
            join_command(&words)
        );
    }
    assert_eq!(
        join_command(&["rust-analyzer"]),
        "rust-analyzer",
        "plain words stay plain"
    );
}

#[test]
fn uris_round_trip_and_columns_count_utf16() {
    for path in ["/a/b.rs", "/my docs/é#1?.rs", "/x/日本.rs"] {
        assert_eq!(
            path_of(&uri(Path::new(path))).as_deref(),
            Some(Path::new(path))
        );
    }
    assert_eq!(uri(Path::new("/a b/c.rs")), "file:///a%20b/c.rs");
    // The drive-letter rule is Windows's alone, and needs an ASCII letter.
    let drive = path_of("file:///C:/dir/x.rs").unwrap();
    if cfg!(windows) {
        assert_eq!(drive, Path::new("C:/dir/x.rs"));
        assert_eq!(path_of("file:///%C3%A9:/x").unwrap(), Path::new("/é:/x"));
    } else {
        assert_eq!(drive, Path::new("/C:/dir/x.rs"));
    }
    // `localhost` is this machine; another host is no local path.
    assert_eq!(
        path_of("file://localhost/a/b.rs").as_deref(),
        Some(Path::new("/a/b.rs"))
    );
    assert_eq!(
        path_of("file://LOCALHOST/a").as_deref(),
        Some(Path::new("/a"))
    );
    assert_eq!(path_of("file://server/share/a.rs"), None);
    assert_eq!(path_of("file://"), None);
    assert_eq!(path_of("https://example.com/x"), None);
    assert_eq!(path_of("file:///bad%zz"), None);
    // "😀" is two UTF-16 units, "é" one.
    assert_eq!(utf16_column("a😀éb", 0), 1);
    assert_eq!(utf16_column("a😀éb", 2), 4);
    assert_eq!(utf16_column("a😀éb", 3), 5);
}

#[test]
fn frames_that_cannot_be_used_are_skipped_and_lost_framing_ends() {
    let frame = |body: &str| format!("Content-Length: {}\r\n\r\n{body}", body.len());
    // Not JSON, too large, a header line too long to keep, then a good message: the
    // first two are skipped and the third is read past.
    let stream = [
        frame("not json"),
        frame(&format!("[{}]", "1,".repeat(40) + "1")),
        format!(
            "X-Long: {}\r\n{}",
            "a".repeat(MAX_HEADER_LINE_BYTES * 3),
            frame("{\"id\":1}")
        ),
    ]
    .concat();
    let mut reader = BufReader::with_capacity(64, std::io::Cursor::new(stream));
    assert_eq!(read_frame(&mut reader, 64), Frame::Skipped);
    assert_eq!(read_frame(&mut reader, 64), Frame::Skipped);
    assert_eq!(
        read_frame(&mut reader, 64),
        Frame::Message(json!({ "id": 1 }))
    );
    assert_eq!(read_frame(&mut reader, 64), Frame::End);

    // Headers without a length, or a length only past the header limit: framing is lost.
    let no_length = std::io::Cursor::new("X-A: 1\r\n\r\n{}");
    assert_eq!(read_frame(&mut BufReader::new(no_length), 64), Frame::End);
    let mut many_headers = String::new();
    for i in 0..MAX_HEADERS {
        write!(many_headers, "X-H-{i}: 1\r\n").unwrap();
    }
    many_headers.push_str("Content-Length: 2\r\n\r\n{}");
    let many = std::io::Cursor::new(many_headers);
    assert_eq!(read_frame(&mut BufReader::new(many), 64), Frame::End);
    // A body cut short by the end of the stream, oversized or not.
    for cut in [
        "Content-Length: 9\r\n\r\n{}",
        "Content-Length: 999\r\n\r\n{}",
    ] {
        let cut = std::io::Cursor::new(cut);
        assert_eq!(read_frame(&mut BufReader::new(cut), 64), Frame::End);
    }
}

#[test]
fn huge_numbers_saturate_and_definitions_parse_every_shape() {
    let max = u64::from(u32::MAX);
    let (_, version, problems) = diagnostics_of(&json!({ "uri": "file:///a.rs", "diagnostics": [{
        "range": { "start": { "line": max, "character": max },
                   "end": { "line": max, "character": max } },
        "message": "far" }] }))
    .unwrap();
    assert_eq!(
        (problems[0].line, problems[0].column, problems[0].end_column),
        (u32::MAX, u32::MAX, u32::MAX)
    );
    // The document version comes along when the server gives one that fits an `i32`.
    assert_eq!(version, None);
    let version_of = |version: Value| {
        diagnostics_of(&json!({ "uri": "file:///a.rs", "version": version, "diagnostics": [] }))
            .unwrap()
            .1
    };
    assert_eq!(version_of(json!(7)), Some(7));
    assert_eq!(version_of(json!(i32::MAX)), Some(i32::MAX));
    assert_eq!(version_of(Value::Null), None);
    assert_eq!(version_of(json!(u64::MAX)), None);
    assert_eq!(version_of(json!("7")), None);
    let at = |line: u64, character: u64| {
        json!({ "start": { "line": line, "character": character },
                "end": { "line": line, "character": character } })
    };
    let place = |line, column| Location {
        path: PathBuf::from("/b.rs"),
        line,
        column,
    };
    assert_eq!(
        location_of(&json!({ "uri": "file:///b.rs", "range": at(2, 4) })),
        Some(place(3, 5))
    );
    assert_eq!(
        location_of(
            &json!([{ "targetUri": "file:///b.rs", "targetSelectionRange": at(0, 0),
            "targetRange": at(9, 9) }])
        ),
        Some(place(1, 1))
    );
    assert_eq!(
        location_of(&json!({ "uri": "file:///b.rs", "range": at(max, max) })),
        Some(place(u32::MAX, u32::MAX))
    );
    assert_eq!(
        location_of(&json!({ "uri": "file:///b.rs", "range": at(max + 1, 0) })),
        None,
        "a line past u32 is not truncated"
    );
    assert_eq!(location_of(&json!([])), None);
    assert_eq!(location_of(&Value::Null), None);
}
