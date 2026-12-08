//! Enter that keeps the line's indentation.

use super::{Block, Env, Sel, leading_ws};

/// Closers of the openers that indent the next line one level deeper.
const PAIRS: [(char, char); 3] = [('{', '}'), ('[', ']'), ('(', ')')];

/// Enter in place of the selection: the new line starts at the current line's indentation, one
/// level deeper after an opening bracket (or a `:` where that opens a block); between a bracket
/// pair the closer moves to a line of its own at the original indentation.
pub(super) fn newline(block: &Block, sel: Sel, env: &Env<'_>) -> (Block, Sel) {
    let (lo, hi) = sel.sorted();
    let (line, column) = block.pos(lo);
    let current = &block.lines[line];
    let before: String = current.chars().take(column).collect();
    let indent: String = before.chars().take(leading_ws(&before)).collect();
    let eol = if current.ends_with('\r') {
        "\r\n"
    } else {
        "\n"
    };
    let opener = before.trim_end().chars().last();
    let deeper = opener.is_some_and(|c| PAIRS.iter().any(|(open, _)| *open == c))
        || (env.colon_opens && opener == Some(':'));
    let unit = env.indent.unit();
    let text: Vec<char> = block.text().chars().collect();
    let next = text.get(hi).copied();
    let closes = opener
        .and_then(|open| PAIRS.iter().find(|(o, _)| *o == open))
        .is_some_and(|(_, close)| next == Some(*close));
    let mut insert = format!("{eol}{indent}");
    if deeper {
        insert.push_str(&unit);
    }
    let caret = lo + insert.chars().count();
    if closes {
        insert.push_str(eol);
        insert.push_str(&indent);
    }
    let mut chars = text;
    chars.splice(lo..hi, insert.chars());
    let text: String = chars.into_iter().collect();
    (Block::parse(&text, block.more_after), Sel::caret(caret))
}
