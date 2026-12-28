//! How the matches of one pattern follow each other in a text.
//!
//! A match reads a key, its value and the mark that ends the value. The next
//! search starts where the *value* ends, never where the match does, so the
//! mark still stands before the key that follows it: what one match hides or
//! leaves never decides what is found next. A value that is no string of its
//! own (a bare word, what stands for a secret) is read again for what it
//! holds: its last word may be the next key (`a.password = b.password = "…"`),
//! and a URL or a path may carry a query with a secret. Each byte is read a
//! bounded number of times, so a text is scanned in linear time.

use super::login::is_login;
use super::{Groups, ValueForm};
use regex_automata::util::captures::Captures;
use regex_automata::{Anchored, Input};
use std::ops::Range;

/// What a match read as the value of its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value {
    /// A secret: hidden.
    Secret,
    /// A bare word of a config file or a query's value: hidden, and its last
    /// word is read again as text.
    Bare,
    /// What only stands for a secret, a bare word in code, or what its text says
    /// is no value ([`judged`]): hides nothing.
    Exempt,
}

/// One match of a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    /// Where the match starts.
    pub(super) start: usize,
    /// The bytes of its value.
    pub(super) range: Range<usize>,
    pub(super) value: Value,
}

impl Reading {
    /// The bytes this match hides.
    pub(super) fn secret(&self) -> Option<Range<usize>> {
        (self.value != Value::Exempt).then(|| self.range.clone())
    }
}

impl Groups {
    /// The match `captures` holds in `text`, of the pattern these groups belong
    /// to, in a source whose values are written as `form` says: the first value
    /// group that took part, else the whole match.
    pub(super) fn read(&self, text: &str, captures: &Captures, form: ValueForm) -> Option<Reading> {
        let whole = captures.get_match()?;
        let first = |groups: &[usize]| groups.iter().find_map(|&group| captures.get_group(group));
        let (span, value) = if let Some(bare) = first(&self.bare) {
            let value = match form {
                ValueForm::Code => Value::Exempt,
                ValueForm::Config => Value::Bare,
            };
            (bare, value)
        } else if let Some(query) = first(&self.query) {
            (query, Value::Bare)
        } else if let Some(template) = first(&self.template) {
            (template, Value::Exempt)
        } else {
            let secret = first(&self.secret).unwrap_or(whole.span());
            let login = first(&self.login).is_some();
            let next_line = first(&self.next_line).is_some();
            (secret, judged(text, secret.range(), login, next_line))
        };
        Some(Reading {
            start: whole.start(),
            range: span.range(),
            value,
        })
    }
}

/// What `text` says of a match's secret, the bytes `value`. Base64 where a `login`
/// is written is one only when it decodes to it, and a quoted run on the
/// `next_line` after its key is a key of its own when a `:` follows it (the first
/// field of a YAML mapping: `secret:\n  "name": …`).
pub(super) fn judged(text: &str, value: Range<usize>, login: bool, next_line: bool) -> Value {
    let is_key = || {
        text.get(value.end..).is_some_and(|rest| {
            rest.trim_start_matches(['\\', '"', '\'', '`'])
                .trim_start_matches([' ', '\t'])
                .starts_with(':')
        })
    };
    if (login && !text.get(value.clone()).is_some_and(is_login)) || (next_line && is_key()) {
        Value::Exempt
    } else {
        Value::Secret
    }
}

/// Where a search of `text` starts, and whether a match must start there.
pub(super) fn input(text: &str, from: usize, anchored: Anchored) -> Input<'_> {
    Input::new(text).range(from..).anchored(anchored)
}

/// Every secret of `text` one pattern finds, in order, given to `keep`.
/// `search` is that pattern's search: its first match at or after a position.
pub(super) fn secrets(
    text: &str,
    mut search: impl FnMut(usize, Anchored) -> Option<Reading>,
    mut keep: impl FnMut(Range<usize>),
) {
    let mut from = 0;
    while from <= text.len()
        && let Some(found) = search(from, Anchored::No)
    {
        if let Some(secret) = found.secret() {
            keep(secret);
        }
        let next = match found.value {
            Value::Secret => found.range.end,
            Value::Bare => last_word(text, &found.range),
            Value::Exempt => {
                queries(text, &found.range, &mut search, &mut keep);
                last_word(text, &found.range)
            }
        };
        from = if next > found.start {
            next
        } else {
            text.ceil_char_boundary(found.start + 1)
                .max(found.start + 1)
        };
    }
}

/// The secrets of the query (`?key=value&key=value`) inside `value`, one that
/// hides nothing as a whole.
fn queries(
    text: &str,
    value: &Range<usize>,
    search: &mut impl FnMut(usize, Anchored) -> Option<Reading>,
    keep: &mut impl FnMut(Range<usize>),
) {
    let mut from = value.start;
    while let Some(mark) = text
        .get(from..value.end)
        .and_then(|rest| memchr::memchr2(b'?', b'&', rest.as_bytes()))
        .map(|offset| from + offset)
    {
        from = mark + 1;
        if let Some(found) = search(mark, Anchored::Yes) {
            if let Some(secret) = found.secret() {
                keep(secret);
            }
            from = from.max(found.range.end);
        }
    }
}

/// Where the last word of `value` starts, the character before it included:
/// a key is read with the one before it. The operator a bare word took
/// (`b.password=` before a quote, `=$` before a brace) belongs to the word.
fn last_word(text: &str, value: &Range<usize>) -> usize {
    let word = text
        .get(value.clone())
        .unwrap_or_default()
        .trim_end_matches([':', '=', '$'])
        .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let start = value.start + word.len();
    text.floor_char_boundary(start.saturating_sub(1))
}
