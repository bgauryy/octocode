//! Protocol positions (0-based lines, UTF-16 columns) and the editor's character indices.

use serde_json::Value;

use super::uint;

/// A place in a text as the protocol counts it: a 0-based line and a 0-based column in
/// UTF-16 units. A line ends at `\n`, `\r\n` or a lone `\r` (LSP 3.17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// A span of text between two positions; `end` is exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// The protocol position of a character index (counted in Rust `char`s); an index past the
/// end is the end of the text.
pub fn position_of(text: &str, char_index: usize) -> Position {
    let mut position = Position::default();
    let mut chars = text.chars().take(char_index).peekable();
    while let Some(c) = chars.next() {
        match c {
            // `\r\n` ends a line; the `\r` is not a column of it.
            '\r' if chars.peek() == Some(&'\n') => {}
            // An index between `\r` and `\n` is the end of the line.
            '\r' if chars.peek().is_none() && text.chars().nth(char_index) == Some('\n') => {}
            // `\n`, and a lone `\r`, end a line.
            '\n' | '\r' => {
                position.line += 1;
                position.character = 0;
            }
            c => position.character += utf16_units(c),
        }
    }
    position
}

/// The character index of a protocol position. A line past the end is the end of the text;
/// a column past the line's end is the line's end (before its `\n`, `\r\n` or `\r`); a
/// column inside a surrogate pair is the start of that character.
pub fn char_index_of(text: &str, position: Position) -> usize {
    let mut index = 0usize;
    let mut chars = text.chars().peekable();
    let mut line = 0u32;
    while line < position.line {
        match chars.next() {
            Some('\n') => line += 1,
            Some('\r') => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    index += 1;
                }
                line += 1;
            }
            Some(_) => {}
            None => return index,
        }
        index += 1;
    }
    let mut units = 0usize;
    let wanted = position.character as usize;
    while let Some(&c) = chars.peek() {
        if matches!(c, '\n' | '\r') {
            break;
        }
        if units + c.len_utf16() > wanted {
            break;
        }
        units += c.len_utf16();
        index += 1;
        chars.next();
    }
    index
}

/// The character offset of a UTF-16 offset into a string (clamped; inside a surrogate pair
/// is the start of that character).
pub(super) fn char_offset_of_utf16(text: &str, units: usize) -> usize {
    let mut seen = 0usize;
    let mut index = 0usize;
    for c in text.chars() {
        if seen + c.len_utf16() > units {
            break;
        }
        seen += c.len_utf16();
        index += 1;
    }
    index
}

pub(crate) fn position(value: &Value) -> Option<Position> {
    Some(Position {
        line: uint(value.get("line")?)?,
        character: uint(value.get("character")?)?,
    })
}

pub(crate) fn range(value: &Value) -> Option<Range> {
    Some(Range {
        start: position(value.get("start")?)?,
        end: position(value.get("end")?)?,
    })
}

/// The column of a character position in a line as the protocol counts it: 1-based, in
/// UTF-16 units. `chars` is how many characters come before the position.
pub fn utf16_column(line: &str, chars: usize) -> u32 {
    line.chars()
        .take(chars)
        .map(utf16_units)
        .fold(1, u32::saturating_add)
}

/// A character's length in UTF-16 units: 2 outside the Basic Multilingual Plane, else 1.
fn utf16_units(c: char) -> u32 {
    if c.len_utf16() == 2 { 2 } else { 1 }
}

#[cfg(test)]
mod tests;
