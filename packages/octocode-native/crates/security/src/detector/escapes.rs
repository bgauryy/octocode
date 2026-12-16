//! The blanks of a text held in a string.
//!
//! A string writes a line break or a tab of the text it holds as an escape: no
//! blank stands between a label and its value there (`\"token\":\n  \"…\"`), and a
//! token behind one (`"…\nAKIA…"`) starts at no word boundary, for the escape's
//! letter is a word character. So a pattern reads such a text with the blanks in
//! the escapes' place, every byte at its offset. A pattern that spells escapes
//! itself ([`SecretPattern::reads_escapes`]) reads the text as written.
//!
//! [`SecretPattern::reads_escapes`]: super::super::patterns::SecretPattern::reads_escapes

/// The blank an escape of letter `byte` stands for. A carriage return reads as a
/// space: it goes before a line break, where one is as good as the other.
fn blank(byte: u8) -> Option<u8> {
    match byte {
        b'n' => Some(b'\n'),
        b'r' => Some(b' '),
        b't' => Some(b'\t'),
        _ => None,
    }
}

/// `text` with every escaped blank, however many backslashes it has, written as
/// that blank behind spaces; `None` when it holds none, and reads as it is.
pub(super) fn as_blanks(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut read: Option<Vec<u8>> = None;
    let mut run = 0..0;
    for slash in memchr::memchr_iter(b'\\', bytes) {
        run = if run.end == slash { run.start } else { slash }..slash + 1;
        if let Some(blank) = bytes.get(run.end).copied().and_then(blank) {
            let read = read.get_or_insert_with(|| bytes.to_vec());
            read[run.clone()].fill(b' ');
            read[run.end] = blank;
        }
    }
    String::from_utf8(read?).ok()
}

/// Whether `text` is blanks alone, each as it is or written as an escape.
pub(super) fn is_blank(text: &str) -> bool {
    let mut escape = false;
    text.bytes().all(|byte| {
        let after_slash = std::mem::replace(&mut escape, byte == b'\\');
        escape || byte.is_ascii_whitespace() || (after_slash && blank(byte).is_some())
    })
}
