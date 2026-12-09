//! The tokenizer: one line at a time, from the state at its start.

use std::ops::Range;

use super::{Kind, Language, State};

/// The longest escape in a character literal, in characters: `'\n'`, `'\u{1F600}'`.
const CHAR_LITERAL_REACH: usize = 12;

impl Language {
    /// Splits one line (without its newline) into stretches of one kind each, given the
    /// state at its start, and returns the state at its end. The stretches cover the line
    /// in order with no gaps.
    pub fn line(&self, text: &str, mut state: State) -> (Vec<(Range<usize>, Kind)>, State) {
        let mut spans: Vec<(Range<usize>, Kind)> = Vec::new();
        let mut push = |range: Range<usize>, kind: Kind| {
            if range.is_empty() {
                return;
            }
            match spans.last_mut() {
                Some((last, last_kind)) if *last_kind == kind && last.end == range.start => {
                    last.end = range.end;
                }
                _ => spans.push((range, kind)),
            }
        };
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            match state {
                State::BlockComment => {
                    let Some((_, close)) = &self.block_comment else {
                        // A language without block comments cannot be inside one.
                        state = State::Code;
                        continue;
                    };
                    let close = close.as_str();
                    let end = rest
                        .find(close)
                        .map_or(text.len(), |found| at + found + close.len());
                    if end < text.len() || rest.ends_with(close) {
                        state = State::Code;
                    }
                    push(at..end, Kind::Comment);
                    at = end;
                }
                State::LongString(which) => {
                    let close = self.long_strings[which].1.as_str();
                    if let Some(found) = find_unescaped(rest, close) {
                        push(at..at + found + close.len(), Kind::Text);
                        at += found + close.len();
                        state = State::Code;
                    } else {
                        push(at..text.len(), Kind::Text);
                        at = text.len();
                    }
                }
                State::Code => {
                    if self
                        .line_comments
                        .iter()
                        .any(|marker| rest.starts_with(marker.as_str()))
                    {
                        push(at..text.len(), Kind::Comment);
                        at = text.len();
                    } else if let Some((open, _)) = self
                        .block_comment
                        .as_ref()
                        .filter(|(open, _)| rest.starts_with(open.as_str()))
                    {
                        push(at..at + open.len(), Kind::Comment);
                        at += open.len();
                        state = State::BlockComment;
                    } else if let Some(which) = self
                        .long_strings
                        .iter()
                        .position(|(open, _)| rest.starts_with(open.as_str()))
                    {
                        let open = self.long_strings[which].0.len();
                        push(at..at + open, Kind::Text);
                        at += open;
                        state = State::LongString(which);
                    } else {
                        at = self.code(text, at, &mut push);
                    }
                }
            }
        }
        (spans, state)
    }

    /// One token of code starting at `at`: a string, a number, a word or one other
    /// character. Returns where the next token starts.
    fn code(&self, text: &str, at: usize, push: &mut impl FnMut(Range<usize>, Kind)) -> usize {
        let rest = &text[at..];
        let Some(first) = rest.chars().next() else {
            return text.len();
        };
        if self.quotes.contains(&first) {
            let body = &rest[first.len_utf8()..];
            let mut qbuf = [0u8; 4];
            let quote = first.encode_utf8(&mut qbuf);
            let closed = find_unescaped(body, quote);
            let short = first == '\'' && self.short_single_quote;
            // A character literal is one character or one escape between the quotes;
            // anything else after a single quote is a lifetime or an apostrophe.
            let is_char = |inside: &str| {
                inside.chars().count() == 1
                    || (inside.starts_with('\\') && inside.chars().count() <= CHAR_LITERAL_REACH)
            };
            let end = match closed {
                Some(found) if short && !is_char(&body[..found]) => None,
                Some(found) => Some(at + first.len_utf8() + found + first.len_utf8()),
                None if short => None,
                // An unterminated string runs to the end of the line.
                None => Some(text.len()),
            };
            return if let Some(end) = end {
                push(at..end, Kind::Text);
                end
            } else {
                push(at..at + first.len_utf8(), Kind::Plain);
                at + first.len_utf8()
            };
        }
        if first.is_ascii_digit() {
            let length = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            push(at..at + length, Kind::Number);
            return at + length;
        }
        if first.is_alphabetic() || first == '_' {
            let length = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = &rest[..length];
            let kind = if self
                .keywords
                .binary_search_by(|kw| kw.as_str().cmp(word))
                .is_ok()
            {
                Kind::Keyword
            } else {
                Kind::Plain
            };
            push(at..at + length, kind);
            return at + length;
        }
        push(at..at + first.len_utf8(), Kind::Plain);
        at + first.len_utf8()
    }
}

/// Where `needle` first occurs in `text` without a backslash escaping it.
fn find_unescaped(text: &str, needle: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(needle) {
        let at = from + found;
        let backslashes = text[..at].bytes().rev().take_while(|b| *b == b'\\').count();
        if backslashes % 2 == 0 {
            return Some(at);
        }
        from = at + needle.len();
    }
    None
}
