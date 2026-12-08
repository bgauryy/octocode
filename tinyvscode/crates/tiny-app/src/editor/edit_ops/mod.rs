//! Editing operations that egui's text widget does not have: indent and outdent of the selected
//! lines, a newline that keeps the indentation, comment toggles, moving, copying and deleting
//! lines, and brackets and quotes that close themselves.
//!
//! Each operation is a pure function over a [`Block`]: the whole lines the selection touches,
//! plus one line above and below when there is one. It returns the block's new text and the new
//! selection. [`keys`] takes the keys before the widget does, and [`keys::run`] runs the palette
//! commands; both replace the block in the editor's text as one undo step.

mod comment;
mod indent;
pub(crate) mod keys;
mod lines;
mod newline;
mod pairs;

#[cfg(test)]
mod tests;

use crate::editor::indent::Indent;

/// A selection in characters: where it started and where the caret is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sel {
    pub anchor: usize,
    pub head: usize,
}

impl Sel {
    pub(crate) fn caret(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    fn sorted(self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    /// The selection moved by `delta` characters (the block's start in the text).
    pub(crate) fn shifted(self, delta: isize) -> Self {
        let shift = |at: usize| at.saturating_add_signed(delta);
        Self {
            anchor: shift(self.anchor),
            head: shift(self.head),
        }
    }
}

/// What an operation needs to know about the file.
pub(crate) struct Env<'a> {
    pub indent: Indent,
    pub line_comment: Option<&'a str>,
    pub block_comment: Option<(&'a str, &'a str)>,
    /// A trailing `:` opens a block (Python).
    pub colon_opens: bool,
    /// The quotes that close themselves.
    pub quotes: &'a [char],
    /// A single quote can stand alone (a Rust lifetime) and never closes itself.
    pub lone_single_quote: bool,
}

/// An operation a key or a command asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// Tab: one level more on each selected line, or one level inserted at the caret.
    Indent,
    /// Shift+Tab: one level less on each selected line.
    Outdent,
    /// Enter, keeping the line's indentation.
    Newline,
    ToggleLineComment,
    ToggleBlockComment,
    MoveLineUp,
    MoveLineDown,
    CopyLineUp,
    CopyLineDown,
    DeleteLine,
    /// A bracket or quote typed: closed, wrapped around the selection, or stepped over.
    Type(char),
    /// Backspace between an empty pair.
    DeletePair,
}

/// Whole lines of the text, split at `\n` (a `\r` stays on its line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    lines: Vec<String>,
    /// More text follows the block: it ends with a newline, and its last entry is the empty
    /// text after that newline, not a line of its own.
    more_after: bool,
}

impl Block {
    /// The block `text`; `more_after` when the text goes on after it.
    pub(crate) fn parse(text: &str, more_after: bool) -> Self {
        Self {
            lines: text.split('\n').map(str::to_owned).collect(),
            more_after,
        }
    }

    /// The number of real lines (the entry after a final newline is not one when text follows).
    fn real(&self) -> usize {
        self.lines.len() - usize::from(self.more_after)
    }

    fn with_lines(&self, lines: Vec<String>) -> Self {
        Self {
            lines,
            more_after: self.more_after,
        }
    }

    pub(crate) fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// The line and column (in characters) of character `at`.
    fn pos(&self, at: usize) -> (usize, usize) {
        let mut left = at;
        for (index, line) in self.lines.iter().enumerate() {
            let len = line.chars().count();
            if left <= len {
                return (index, left);
            }
            left -= len + 1;
        }
        let last = self.lines.len().saturating_sub(1);
        (last, self.lines.get(last).map_or(0, |l| l.chars().count()))
    }

    /// The character offset of a line and column.
    fn offset(&self, (line, column): (usize, usize)) -> usize {
        let before: usize = self.lines[..line.min(self.lines.len())]
            .iter()
            .map(|l| l.chars().count() + 1)
            .sum();
        before + column
    }

    /// The lines a selection touches; a selection that ends at the start of a line leaves that
    /// line out, as it selects none of its text.
    fn touched(&self, sel: Sel) -> (usize, usize) {
        let (lo, hi) = sel.sorted();
        let (first, _) = self.pos(lo);
        let (mut last, column) = self.pos(hi);
        if last > first && column == 0 {
            last -= 1;
        }
        (first, last)
    }

    /// Maps both ends of `sel` through `map`, which takes and gives a line and column.
    fn map_sel(
        &self,
        sel: Sel,
        after: &Self,
        map: impl Fn((usize, usize)) -> (usize, usize),
    ) -> Sel {
        Sel {
            anchor: after.offset(map(self.pos(sel.anchor))),
            head: after.offset(map(self.pos(sel.head))),
        }
    }
}

/// Whether a line holds only whitespace (a `\r` counts as whitespace).
fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The leading spaces and tabs of a line, in characters.
fn leading_ws(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Runs `op` on `block` with `sel` in block characters; `None` when it changes nothing.
pub(crate) fn apply(block: &Block, sel: Sel, env: &Env<'_>, op: Op) -> Option<(Block, Sel)> {
    match op {
        Op::Indent => Some(indent::indent(block, sel, env)),
        Op::Outdent => indent::outdent(block, sel, env),
        Op::Newline => Some(newline::newline(block, sel, env)),
        Op::ToggleLineComment => comment::toggle_line(block, sel, env),
        Op::ToggleBlockComment => comment::toggle_block(block, sel, env),
        Op::MoveLineUp => lines::move_up(block, sel),
        Op::MoveLineDown => lines::move_down(block, sel),
        Op::CopyLineUp => Some(lines::copy(block, sel, true)),
        Op::CopyLineDown => Some(lines::copy(block, sel, false)),
        Op::DeleteLine => Some(lines::delete(block, sel)),
        Op::Type(ch) => pairs::type_char(block, sel, env, ch),
        Op::DeletePair => pairs::delete_pair(block, sel, env),
    }
}
