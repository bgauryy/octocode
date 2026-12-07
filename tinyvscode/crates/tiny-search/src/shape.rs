//! The shown text of a matching line: trimmed, at most [`MAX_MATCH_CHARS`] characters, and
//! kept around its match.

use crate::query::MAX_MATCH_CHARS;

/// Characters kept before a match that would not fit in [`MAX_MATCH_CHARS`] otherwise.
const LEAD_CHARS: usize = 60;
/// What a line kept from the middle starts with.
const ELLIPSIS: char = '…';

/// The shown text of a matching line and where its match is in it; `hit` is a byte range of
/// `line`. Only a window around the match is decoded, so a line of many megabytes costs no
/// more than a short one.
pub(crate) fn shape(line: &[u8], hit: Option<(usize, usize)>) -> (String, Option<(usize, usize)>) {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let start = line
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(line.len());
    let (at, end) = hit.map_or((start, start), |(at, end)| {
        (at.clamp(start, line.len()), end.clamp(start, line.len()))
    });
    // A character is at most four bytes: these windows hold every character kept.
    let from = char_start(line, at.saturating_sub(4 * LEAD_CHARS).max(start));
    let end_kept = char_start(line, end.min(at + 4 * MAX_MATCH_CHARS));
    let to = char_start(
        line,
        end_kept.saturating_add(4 * MAX_MATCH_CHARS).min(line.len()),
    );
    let before = String::from_utf8_lossy(&line[from..at]);
    let matched = String::from_utf8_lossy(&line[at..end_kept]);
    let after = String::from_utf8_lossy(&line[end_kept..to]);

    let before_chars = before.chars().count();
    let fits = before_chars + matched.chars().count() <= MAX_MATCH_CHARS;
    let mut text = String::new();
    let before = if from > start || (!fits && before_chars > LEAD_CHARS) {
        text.push(ELLIPSIS);
        let skip = before_chars.saturating_sub(LEAD_CHARS);
        before
            .char_indices()
            .nth(skip)
            .map_or("", |(index, _)| &before[index..])
    } else {
        &before
    };
    text.push_str(before);
    let hit_at = text.len();
    text.push_str(&matched);
    let hit_end = text.len();
    text.push_str(&after);
    if let Some((index, _)) = text.char_indices().nth(MAX_MATCH_CHARS) {
        text.truncate(index);
    }
    text.truncate(text.trim_end().len());
    let hit = hit.map(|_| (hit_at.min(text.len()), hit_end.min(text.len())));
    (text, hit)
}

/// `index`, moved back to the start of the UTF-8 character it falls in.
fn char_start(bytes: &[u8], mut index: usize) -> usize {
    while index > 0 && index < bytes.len() && bytes[index] & 0b1100_0000 == 0b1000_0000 {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_keeps_its_match_in_view() {
        // A match far into a long line: the text starts shortly before it, with an ellipsis.
        let line = format!("{}needle{}\n", "x".repeat(10_000), "y".repeat(10_000));
        let (text, hit) = shape(line.as_bytes(), Some((10_000, 10_006)));
        let (at, end) = hit.unwrap();
        assert_eq!(&text[at..end], "needle");
        assert!(text.starts_with(ELLIPSIS));
        assert_eq!(text[ELLIPSIS.len_utf8()..at].chars().count(), LEAD_CHARS);
        assert_eq!(text.chars().count(), MAX_MATCH_CHARS);

        // A short line is kept whole, without its blanks; a match near the start of a long
        // line keeps the start.
        assert_eq!(
            shape(b"\t  let x = 1;  \r\n", Some((7, 8))),
            ("let x = 1;".to_owned(), Some((4, 5)))
        );
        let start = format!("needle{}", "z".repeat(1_000));
        let (text, hit) = shape(start.as_bytes(), Some((0, 6)));
        assert_eq!((hit, text.chars().count()), (Some((0, 6)), MAX_MATCH_CHARS));

        // Invalid UTF-8 and multi-byte characters around the match keep the range right.
        let mixed = "é".repeat(500) + "needle";
        let mut bytes = mixed.into_bytes();
        bytes.insert(3, 0xFF);
        let at = bytes.len() - 6;
        let (text, hit) = shape(&bytes, Some((at, at + 6)));
        let (at, end) = hit.unwrap();
        assert_eq!(&text[at..end], "needle");
    }
}
