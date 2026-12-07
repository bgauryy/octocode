//! Snippet text reduced to the plain text it inserts.

use std::iter::Peekable;
use std::str::Chars;

/// Snippet text reduced to what it inserts, and where its first tab stop is (`$1` before
/// `$2`…, `$0` last), as a character offset into that text.
///
/// `${1:x}` and `${VAR:x}` become `x` (nested ones too), `${1|a,b|}` becomes `a`, `$1`,
/// `${1}` and transforms become nothing, and `\$`, `\}`, `\\` become `$`, `}`, `\`. A known
/// variable ([`SNIPPET_VARIABLES`]) has no value here, so it becomes its default or nothing;
/// an unknown `$VAR` becomes its name (as the snippet grammar says). A choice that never
/// closes is kept as written and is no tab stop; other malformed parts keep what was read.
pub fn strip_snippet(snippet: &str) -> (String, Option<usize>) {
    let mut parser = Snippet {
        chars: snippet.chars().peekable(),
        out: String::with_capacity(snippet.len()),
        len: 0,
        stops: Vec::new(),
    };
    parser.body(false);
    let first = parser
        .stops
        .iter()
        .filter(|(number, _)| *number > 0)
        .min_by_key(|(number, _)| *number)
        .or_else(|| parser.stops.iter().find(|(number, _)| *number == 0))
        .map(|(_, at)| *at);
    (parser.out, first)
}

/// The variables the snippet grammar defines. The editor fills none of them in.
pub const SNIPPET_VARIABLES: &[&str] = &[
    "TM_SELECTED_TEXT",
    "TM_CURRENT_LINE",
    "TM_CURRENT_WORD",
    "TM_LINE_INDEX",
    "TM_LINE_NUMBER",
    "TM_FILENAME",
    "TM_FILENAME_BASE",
    "TM_DIRECTORY",
    "TM_FILEPATH",
    "RELATIVE_FILEPATH",
    "CLIPBOARD",
    "WORKSPACE_NAME",
    "WORKSPACE_FOLDER",
    "CURSOR_INDEX",
    "CURSOR_NUMBER",
    "CURRENT_YEAR",
    "CURRENT_YEAR_SHORT",
    "CURRENT_MONTH",
    "CURRENT_MONTH_NAME",
    "CURRENT_MONTH_NAME_SHORT",
    "CURRENT_DATE",
    "CURRENT_DAY_NAME",
    "CURRENT_DAY_NAME_SHORT",
    "CURRENT_HOUR",
    "CURRENT_MINUTE",
    "CURRENT_SECOND",
    "CURRENT_SECONDS_UNIX",
    "CURRENT_TIMEZONE_OFFSET",
    "RANDOM",
    "RANDOM_HEX",
    "UUID",
    "BLOCK_COMMENT_START",
    "BLOCK_COMMENT_END",
    "LINE_COMMENT",
];

struct Snippet<'a> {
    chars: Peekable<Chars<'a>>,
    out: String,
    /// `out`'s length in characters.
    len: usize,
    /// Each tab stop's number and character offset, first occurrence first.
    stops: Vec<(u64, usize)>,
}

impl Snippet<'_> {
    fn push(&mut self, c: char) {
        self.out.push(c);
        self.len += 1;
    }

    fn push_str(&mut self, text: &str) {
        for c in text.chars() {
            self.push(c);
        }
    }

    fn stop(&mut self, number: u64) {
        if !self.stops.iter().any(|(seen, _)| *seen == number) {
            self.stops.push((number, self.len));
        }
    }

    /// Text up to the end, or up to an unescaped `}` inside a placeholder.
    fn body(&mut self, inside: bool) {
        while let Some(c) = self.chars.next() {
            match c {
                '\\' => match self.chars.peek() {
                    Some(&next @ ('$' | '}' | '\\')) => {
                        self.chars.next();
                        self.push(next);
                    }
                    _ => self.push('\\'),
                },
                '}' if inside => return,
                '$' => self.dollar(),
                c => self.push(c),
            }
        }
    }

    /// A tab stop's number and its digits as written.
    fn number(&mut self) -> (u64, String) {
        let mut number = 0u64;
        let mut digits = String::new();
        while let Some(c) = self.chars.peek().copied().filter(char::is_ascii_digit) {
            let digit = u64::from(c.to_digit(10).unwrap_or(0));
            number = number.saturating_mul(10).saturating_add(digit);
            digits.push(c);
            self.chars.next();
        }
        (number, digits)
    }

    /// What a variable without a default inserts: nothing for a known one, its name else.
    fn variable(&mut self, name: &str) {
        if !SNIPPET_VARIABLES.contains(&name) {
            self.push_str(name);
        }
    }

    fn name(&mut self) -> String {
        let mut name = String::new();
        while let Some(&c) = self.chars.peek() {
            if !(c.is_ascii_alphanumeric() || c == '_') {
                break;
            }
            name.push(c);
            self.chars.next();
        }
        name
    }

    fn dollar(&mut self) {
        let name_start = |c: &char| c.is_ascii_alphabetic() || *c == '_';
        match self.chars.peek() {
            Some(c) if c.is_ascii_digit() => {
                let (number, _) = self.number();
                self.stop(number);
            }
            Some(c) if name_start(c) => {
                let name = self.name();
                self.variable(&name);
            }
            Some('{') => {
                self.chars.next();
                match self.chars.peek() {
                    Some(c) if c.is_ascii_digit() => {
                        let (number, digits) = self.number();
                        let stops = self.stops.len();
                        self.stop(number);
                        if !self.after_head(None, &digits) {
                            self.stops.truncate(stops);
                        }
                    }
                    Some(c) if name_start(c) => {
                        let name = self.name();
                        self.after_head(Some(name), "");
                    }
                    _ => self.push_str("${"),
                }
            }
            _ => self.push('$'),
        }
    }

    /// What follows `${1` (`digits`) or `${NAME`: `}`, `:default}`, `|choices|}` or
    /// `/transform}`. `false` for a choice that never closes.
    fn after_head(&mut self, variable: Option<String>, digits: &str) -> bool {
        match self.chars.next() {
            Some('}') => {
                if let Some(name) = variable {
                    self.variable(&name);
                }
            }
            Some(':') => self.body(true),
            Some('|') if variable.is_none() => return self.choice(&format!("${{{digits}|")),
            Some('/') => {
                self.skip_transform();
                if let Some(name) = variable {
                    self.variable(&name);
                }
            }
            // Malformed: keep what was read.
            other => {
                if let Some(name) = variable {
                    self.push_str(&name);
                }
                if let Some(other) = other {
                    self.push(other);
                }
            }
        }
        true
    }

    /// `a,b,c|}`: the first choice is inserted. Without the closing `|}`, `head` and
    /// everything read are kept as written, and the answer is `false`.
    fn choice(&mut self, head: &str) -> bool {
        let mut first = true;
        let mut chosen = String::new();
        let mut raw = String::new();
        while let Some(c) = self.chars.next() {
            raw.push(c);
            match c {
                '\\' => match self.chars.peek() {
                    Some(&next @ (',' | '|' | '\\' | '$' | '}')) => {
                        self.chars.next();
                        raw.push(next);
                        if first {
                            chosen.push(next);
                        }
                    }
                    _ if first => chosen.push('\\'),
                    _ => {}
                },
                '|' if self.chars.peek() == Some(&'}') => {
                    self.chars.next();
                    self.push_str(&chosen);
                    return true;
                }
                ',' => first = false,
                c if first => chosen.push(c),
                _ => {}
            }
        }
        self.push_str(head);
        self.push_str(&raw);
        false
    }

    /// `regex/format/options}`, which may hold `${1:/upcase}`-style braces.
    fn skip_transform(&mut self) {
        let mut depth = 0usize;
        while let Some(c) = self.chars.next() {
            match c {
                '\\' => {
                    self.chars.next();
                }
                '{' => depth += 1,
                '}' if depth == 0 => return,
                '}' => depth -= 1,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
