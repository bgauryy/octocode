//! Lays out a compact view from a source's comment and literal regions.
//!
//! Every kept line holds text of one source line and carries that line's
//! number, so a citation is right by construction, with nothing to align
//! afterward. Lines are never joined: a newline can be syntax.

use super::grammars::Spacing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RegionKind {
    /// Removed, and it separates what stands on either side of it.
    Comment,
    /// Kept byte for byte.
    Literal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Region {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) kind: RegionKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Indent {
    /// Layout is syntax in this language.
    Keep,
    Strip,
}

/// What a layout does with the comments a grammar found. Directives, doc
/// comments and `SAFETY:` notes are literals either way (see `directive`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comments {
    /// Every comment stays as it is: only spare layout goes.
    Keep,
    /// Comments go, each one reading as whitespace.
    Drop,
}

/// `source` without its spare whitespace, and without its comments when
/// `comments` drops them. `regions` are sorted and do not overlap.
pub(super) fn lay_out(
    source: &str,
    regions: &[Region],
    indent: Indent,
    spacing: Spacing,
    comments: Comments,
    emit: impl FnMut(usize, &str),
) {
    let mut writer = Writer::new(indent, spacing, emit);
    let mut pos = 0;
    for region in regions {
        writer.code(source.get(pos..region.start).unwrap_or(""));
        let text = source.get(region.start..region.end).unwrap_or("");
        match (region.kind, comments) {
            (RegionKind::Comment, Comments::Drop) => writer.comment(text),
            // A kept comment stands apart from the code before it.
            (RegionKind::Comment, Comments::Keep) => {
                writer.last_code = None;
                writer.literal(text);
            }
            _ => writer.literal(text),
        }
        pos = region.end;
    }
    writer.code(source.get(pos..).unwrap_or(""));
    writer.flush_line();
}

struct Writer<F> {
    indent: Indent,
    spacing: Spacing,
    emit: F,
    /// 1-based number of the source line being written.
    line: usize,
    text: String,
    /// Whitespace seen on this line and not yet written.
    leading: String,
    at_line_start: bool,
    space_pending: bool,
    /// The last line written ended in a backslash-newline.
    continued: bool,
    /// The last byte written, if it was code (a literal's bytes separate
    /// nothing: only its neighbors decide).
    last_code: Option<u8>,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | 0x0b | 0x0c)
}

impl<F: FnMut(usize, &str)> Writer<F> {
    fn new(indent: Indent, spacing: Spacing, emit: F) -> Self {
        Self {
            indent,
            spacing,
            emit,
            line: 1,
            text: String::new(),
            leading: String::new(),
            at_line_start: true,
            space_pending: false,
            continued: false,
            last_code: None,
        }
    }

    fn code(&mut self, code: &str) {
        for piece in code.split_inclusive('\n') {
            match piece.strip_suffix('\n') {
                Some(body) => {
                    self.code_line(body);
                    self.end_line();
                }
                None => self.code_line(piece),
            }
        }
    }

    fn code_line(&mut self, body: &str) {
        // A lone carriage return is a line break to the languages that read
        // one (a JS line terminator): it stays. One ending a CRLF line goes.
        let body = body.strip_suffix('\r').unwrap_or(body);
        let bytes = body.as_bytes();
        let mut start = 0;
        while start < bytes.len() {
            let spaces = bytes[start..].iter().take_while(|b| is_space(**b)).count();
            if spaces > 0 {
                if self.at_line_start {
                    if self.indent == Indent::Keep {
                        self.leading
                            .push_str(body.get(start..start + spaces).unwrap_or(""));
                    }
                } else {
                    self.space_pending = true;
                }
                start += spaces;
                continue;
            }
            let word = bytes[start..].iter().take_while(|b| !is_space(**b)).count();
            self.word(body.get(start..start + word).unwrap_or(""));
            start += word;
        }
    }

    fn word(&mut self, word: &str) {
        let first = word.as_bytes().first().copied();
        let tight = first.is_some_and(|byte| self.spacing.before.contains(&byte));
        self.before_content(tight);
        self.text.push_str(word);
        self.last_code = word.as_bytes().last().copied();
    }

    /// A literal's lines stay exact, and a line it runs across has no
    /// indentation of its own to shape.
    fn literal(&mut self, literal: &str) {
        self.before_content(false);
        self.last_code = None;
        for piece in literal.split_inclusive('\n') {
            self.text.push_str(piece);
            if piece.ends_with('\n') {
                self.flush_line();
            } else {
                self.at_line_start = false;
            }
        }
    }

    fn before_content(&mut self, tight: bool) {
        if self.at_line_start {
            self.text.push_str(&self.leading);
            self.leading.clear();
            self.at_line_start = false;
        }
        let after_tight = self
            .last_code
            .is_some_and(|byte| self.spacing.after.contains(&byte));
        if std::mem::take(&mut self.space_pending) && !tight && !after_tight {
            self.text.push(' ');
        }
    }

    /// A comment reads as whitespace: `a/**/b` is two tokens, and one that
    /// spans lines leaves those lines' breaks.
    fn comment(&mut self, comment: &str) {
        if !self.at_line_start {
            self.space_pending = true;
        }
        for _ in comment.bytes().filter(|byte| *byte == b'\n') {
            self.end_line();
        }
    }

    fn end_line(&mut self) {
        // A line after a backslash-newline is part of the one before (a C
        // macro, a Python or shell continuation), even when it is empty.
        if !self.text.is_empty() || self.continued {
            self.text.push('\n');
        }
        self.flush_line();
    }

    fn flush_line(&mut self) {
        // A `\r` before the row's newline is a CRLF line ending, not text: in
        // a kept comment or literal too, every row ends in `\n` alone.
        if self.text.ends_with("\r\n") {
            self.text.remove(self.text.len() - "\r\n".len());
        }
        self.continued = self.text.ends_with("\\\n");
        if !self.text.is_empty() {
            (self.emit)(self.line, &self.text);
            self.text.clear();
        }
        self.line += 1;
        self.leading.clear();
        self.at_line_start = true;
        self.space_pending = false;
        self.last_code = None;
    }
}

#[cfg(test)]
mod tests;
