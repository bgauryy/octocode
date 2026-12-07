//! Words and places in the text and its layout.

use std::ops::Range;

use eframe::egui::text::CCursor;
use eframe::egui::{Galley, Vec2};

/// A character a symbol's name is made of.
pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The run of word characters around column `at` of `chars`; a lone character that is not a
/// word character; `None` on white space or past the end.
pub(crate) fn word_around(chars: &[char], at: usize) -> Option<Range<usize>> {
    let c = *chars.get(at)?;
    if c.is_whitespace() {
        return None;
    }
    if !is_word(c) {
        return Some(at..at + 1);
    }
    let start = chars[..at]
        .iter()
        .rposition(|c| !is_word(*c))
        .map_or(0, |before| before + 1);
    let end = chars[at..]
        .iter()
        .position(|c| !is_word(*c))
        .map_or(chars.len(), |after| at + after);
    Some(start..end)
}

/// The character of the layout under `local` (a point relative to the layout), if the point
/// is on one.
pub(crate) fn char_under(galley: &Galley, local: Vec2) -> Option<usize> {
    let cursor = galley.cursor_from_pos(local);
    let at = galley.layout_from_cursor(cursor);
    let row = galley.rows.get(at.row)?;
    if local.y < row.min_y() || local.y > row.max_y() {
        return None;
    }
    let x = local.x - row.pos.x;
    let column = row
        .glyphs
        .iter()
        .position(|glyph| x >= glyph.pos.x && x < glyph.pos.x + glyph.advance_width)?;
    Some(usize::from(cursor.index) - usize::from(at.column) + column)
}

/// The word around character `at`, found in its row of the layout (no text is walked).
pub(crate) fn word_at(galley: &Galley, at: usize) -> Option<Range<usize>> {
    let place = galley.layout_from_cursor(CCursor::new(at));
    let row = galley.rows.get(place.row)?;
    let chars: Vec<char> = row.glyphs.iter().map(|glyph| glyph.chr).collect();
    let row_start = at - usize::from(place.column);
    word_around(&chars, usize::from(place.column))
        .map(|word| row_start + word.start..row_start + word.end)
}

/// The byte offset of character `at` of `text` (its end when past it).
pub(crate) fn byte_at(text: &str, at: usize) -> usize {
    text.char_indices()
        .nth(at)
        .map_or(text.len(), |(byte, _)| byte)
}

/// Where the word that ends at the caret starts, and that word.
pub(crate) fn word_before(text: &str, caret: usize) -> (usize, String) {
    let head = &text[..byte_at(text, caret)];
    let word: String = {
        let mut word: Vec<char> = head.chars().rev().take_while(|c| is_word(*c)).collect();
        word.reverse();
        word.into_iter().collect()
    };
    (caret - word.chars().count(), word)
}

/// Whether `c` is one of the server's one-character triggers.
pub(crate) fn is_trigger(triggers: &[String], c: char) -> bool {
    triggers
        .iter()
        .any(|trigger| trigger.chars().eq(std::iter::once(c)))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_around_a_column() {
        let chars: Vec<char> = "let map_1 = a.b(😀);".chars().collect();
        assert_eq!(word_around(&chars, 5), Some(4..9));
        assert_eq!(word_around(&chars, 4), Some(4..9));
        assert_eq!(word_around(&chars, 3), None, "white space");
        assert_eq!(word_around(&chars, 13), Some(13..14), "a lone `.`");
        assert_eq!(word_around(&chars, 16), Some(16..17), "an emoji alone");
        assert_eq!(word_around(&chars, 99), None);
        assert_eq!(word_before("a.ma", 4), (2, "ma".to_owned()));
        assert_eq!(word_before("😀ab", 3), (1, "ab".to_owned()));
        assert_eq!(word_before("x.", 2), (2, String::new()));
    }
}
