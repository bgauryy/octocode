//! Cuts by position of sources whose redaction spans lines: a position is a
//! place in the source as read, and only the bytes the pass replaced are
//! hidden. All secrets are fake.
use super::*;

/// Text no detector reads as a word: `len` characters of a fixed sequence
/// seeded by `seed`.
fn body(seed: u64, len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut state = seed;
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let at = usize::try_from(state >> 33).unwrap_or(0) % ALPHABET.len();
            char::from(ALPHABET[at])
        })
        .collect()
}

fn judge(source: &str, name: &str) -> JudgedText {
    JudgedText::judge(
        source,
        &Path::new("/w/src").join(name),
        &ContentSecurity::new(),
    )
}

/// A key block inside a string that spans lines, as each language writes
/// one: the file, what stands before the key on its first line and after it
/// on its last, and the declared name.
const KEY_BLOCKS: [(&str, &str, &str, &str); 4] = [
    ("k.ts", "const pem = `", "`;", "pem"),
    ("k.py", "KEY = \"\"\"", "\"\"\"", "KEY"),
    ("k.go", "var pemKey = `", "`", "pemKey"),
    ("k.rs", "    let key_text = \"", "\";", "key_text"),
];

/// The key pass hides a key's bytes and no other: what a line holds before
/// the key and after it, the declared name first, and the block's armor are
/// the source's own text at its place, wherever the block stands in its file.
#[test]
fn a_key_block_hides_its_bytes_and_leaves_the_code_around_them() {
    let fillers = ["", "// head\n", "const before = 1;\nconst other = 2;\n"];
    for (seed, (file, lead, tail, name)) in (1u64..).zip(KEY_BLOCKS) {
        for (before, after) in fillers.iter().flat_map(|a| fillers.map(|b| (*a, b))) {
            let (b1, b2) = (body(seed, 64), body(seed + 40, 64));
            let source = format!(
                "{before}{lead}-----BEGIN RSA PRIVATE KEY-----\n{b1}\n{b2}\n-----END RSA PRIVATE KEY-----{tail}\n{after}"
            );
            let judged = judge(&source, file);
            let layout = format!("{file} after {before:?}");
            let first = before.matches('\n').count() + 1;
            let read = judged.lines(first, 4).expect("the block's lines");
            assert!(
                !read.contains(&b1) && !read.contains(&b2) && read.contains("[REDACTED-"),
                "{layout}: {read}"
            );
            assert!(
                read.starts_with(lead) && read.ends_with(tail),
                "{layout}: {read}"
            );

            let at = before.len() + lead.find(name).expect("name");
            let named = at..at + name.len();
            assert!(!judged.exposes(&named), "{layout}: the name is no key byte");
            assert_eq!(judged.cut(named.clone()), name, "{layout}");
            let led = before.len()..before.len() + lead.len();
            assert_eq!(judged.cut(led), lead, "{layout}");
            let end = source.len() - after.len() - 1;
            assert_eq!(judged.cut(end - tail.len()..end), tail, "{layout}");
            // The armor reads as written; every byte of the body is hidden,
            // each line under one placeholder.
            const BEGIN: &str = "-----BEGIN RSA PRIVATE KEY-----";
            const END: &str = "-----END RSA PRIVATE KEY-----";
            let opened = before.len() + lead.len();
            assert_eq!(judged.cut(opened..opened + BEGIN.len()), BEGIN, "{layout}");
            let closed = end - tail.len();
            assert_eq!(judged.cut(closed - END.len()..closed), END, "{layout}");
            let key = opened + BEGIN.len() + 1..closed - END.len() - 1;
            for at in key.clone().filter(|at| source.as_bytes()[*at] != b'\n') {
                assert!(judged.exposes(&(at..at + 1)), "{layout}: byte {at}");
            }
            let shown = judged.cut(key.start + 3..key.end - 3);
            assert!(
                !shown.contains(&b1[..8]) && !shown.contains("[REDACTED]"),
                "{layout}: {shown}"
            );
        }
    }
}

/// The text [`searched_text`] judges is its lines joined by `\n`, borrowed
/// from the source exactly when it is the source's own bytes.
#[test]
fn the_judged_text_is_the_lines_joined_and_borrowed_only_when_unchanged() {
    let cases: [(&[u8], bool); 8] = [
        (b"a\nbc\n\nd\n", true),
        (b"a\nbc", true),
        (b"", true),
        (b"\n\n", true),
        (b"a\r\nb\n", false),
        // A last line's dropped `\r` ends the text: still a prefix of the source.
        (b"a\nb\r", true),
        (b"a\n\xff\nb\n", false),
        ("\u{feff}x\ny\n".as_bytes(), true),
    ];
    for (source, borrowed) in cases {
        let mut seen = None;
        let _ = searched_text(source, |text| {
            seen = Some(text.to_owned());
            None
        });
        let own: Vec<&[u8]> = source.split_inclusive(|byte| *byte == b'\n').collect();
        let lines: Vec<std::borrow::Cow<'_, str>> = own
            .iter()
            .map(
                |line| match octocode_engine::text::Decoded::interior(line).text {
                    std::borrow::Cow::Borrowed(text) => {
                        std::borrow::Cow::Borrowed(text.trim_end_matches(['\n', '\r']))
                    }
                    std::borrow::Cow::Owned(text) => {
                        std::borrow::Cow::Owned(text.trim_end_matches(['\n', '\r']).to_owned())
                    }
                },
            )
            .collect();
        let joined = joined_lines(source, &lines);
        assert_eq!(joined, lines.join("\n"), "{source:?}");
        assert_eq!(seen.as_deref(), Some(&*joined), "{source:?}");
        assert_eq!(
            matches!(joined, std::borrow::Cow::Borrowed(_)),
            borrowed,
            "{source:?}"
        );
    }
}
