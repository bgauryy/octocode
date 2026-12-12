//! Secret detection by the known-format list ([`PATTERNS`]): every match of a
//! pattern hides its secret part, and nothing else is judged.
//!
//! One literal prescan ([`prescan`]) picks the patterns a text can match, so a
//! text that holds none of their literals runs no regex. Each candidate then
//! runs over the whole text in linear time, however long the text is: no
//! window edge can cut a value, and no match hides what follows it ([`scan`]).
//! It runs in the cheapest compiled form that answers exactly for the text,
//! with search caches kept between scans ([`regex_forms`]), and reads the
//! blanks a string writes as escapes ([`escapes`]). The matched secrets of
//! every pattern are joined into one ordered set of byte ranges
//! ([`secret_spans`]), and each range becomes its pattern's placeholder; the
//! text around it stays byte for byte.

use super::patterns::PATTERNS;
use regex_automata::meta::Regex;
use regex_automata::util::iter::Searcher;
use regex_automata::{Input, PatternID};
use std::cell::LazyCell;
use std::ops::Range;
use std::sync::LazyLock;

mod escapes;
mod login;
mod long_line;
mod prescan;
mod regex_forms;
mod request;
mod scan;

/// The prescan gate `build.rs` derives from [`PATTERNS`]: `GATE_LITERALS`
/// (lowercased literal, pattern index) and the `FALLBACK` pattern indices
/// ([`prescan`]).
mod gates {
    include!(concat!(env!("OUT_DIR"), "/secret_gates.rs"));
}

pub use gates::LONGEST_BOUNDED_MATCH;
pub use long_line::{LONG_LINE_BYTES, LongLine};
pub(crate) use request::{holds_credential_as_request, literal_form};

use prescan::prescan_candidates;
use regex_forms::{CACHES, Classes, Search};
pub use regex_forms::{KeptBytes, on_kept_caches};

/// The largest source a read holds whole.
pub const MAX_CONTENT_SIZE: usize = 10 * 1024 * 1024;

/// Each pattern's placeholder, by pattern index.
pub(super) static REPLACEMENTS: LazyLock<Vec<String>> = LazyLock::new(|| {
    PATTERNS
        .iter()
        .map(|p| super::redaction_placeholder(p.name))
        .collect()
});

fn replacement_for(idx: usize) -> &'static str {
    &REPLACEMENTS[idx]
}

/// Capture group name prefix marking the secret part of a match that also
/// spells its non-secret context (an assignment's name, a URL's host).
const SECRET_GROUP: &str = "secret";

/// Capture group name prefix of a label's bare (unquoted) value. In a source
/// that is not a config file a bare word after a label is an identifier, never
/// a value ([`ValueForm::Code`]).
const BARE_GROUP: &str = "secret_bare";

/// Capture group name of a URL query's value: hidden in every source, and like
/// a bare value it has no closing mark of its own.
const QUERY_GROUP: &str = "secret_query";

/// Capture group name of base64 that is a secret only when it decodes to
/// `user:password` ([`login`]).
const LOGIN_GROUP: &str = "secret_login";

/// Capture group name of the line break between a label's operator and its
/// quoted value.
const NEXT_LINE_GROUP: &str = "next_line";

/// How a source writes values after a label: decides whether a bare value
/// is one. A known file kind, never a judgement of the value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValueForm {
    /// Code, or text of no known file: only quoted values after a label are
    /// values (`password = userPass1` names a variable).
    #[default]
    Code,
    /// A config file (`.env`, `.properties`, `.ini`, YAML, TOML, `.conf`,
    /// `.cfg`): a bare value after a label is a value.
    Config,
}

/// The names of `regex`'s capture groups, by group index (none for an
/// unnamed group).
fn group_names(regex: &Regex) -> impl Iterator<Item = Option<&str>> {
    regex.group_info().pattern_names(PatternID::ZERO)
}

/// Capture group name (or its prefix, one per branch of an alternation)
/// marking a branch whose value only stands for a secret (an interpolation,
/// a template placeholder): a match through it hides nothing. The group spans
/// that value, or stands empty where the scan goes on ([`scan`]).
const TEMPLATE_GROUP: &str = "template";

/// The capture groups a pattern's matches are read by ([`Groups::read`]).
struct Groups {
    /// The groups that name a match's secret: one per branch of an
    /// alternation (`secret`, `secret_…`).
    secret: Vec<usize>,
    /// The groups that take a label's bare value.
    bare: Vec<usize>,
    /// The groups that take a query's value.
    query: Vec<usize>,
    /// The groups that take base64 of a login.
    login: Vec<usize>,
    /// The groups that take the line break before a value.
    next_line: Vec<usize>,
    /// The groups that mark a template branch.
    template: Vec<usize>,
}

impl Groups {
    fn of(regex: &Regex) -> Self {
        let named = |takes: fn(&str) -> bool| {
            group_names(regex)
                .enumerate()
                .filter(|(_, name)| name.is_some_and(takes))
                .map(|(index, _)| index)
                .collect()
        };
        Self {
            secret: named(|name| name.starts_with(SECRET_GROUP)),
            bare: named(|name| name.starts_with(BARE_GROUP)),
            query: named(|name| name == QUERY_GROUP),
            login: named(|name| name == LOGIN_GROUP),
            next_line: named(|name| name == NEXT_LINE_GROUP),
            template: named(|name| name.starts_with(TEMPLATE_GROUP)),
        }
    }
}

/// Each pattern's [`Groups`], read once: both compiled forms of a pattern
/// differ only in their classes, so they number their groups alike.
static GROUPS: LazyLock<Vec<std::sync::OnceLock<Groups>>> = LazyLock::new(|| {
    (0..PATTERNS.len())
        .map(|_| std::sync::OnceLock::new())
        .collect()
});

/// The [`Groups`] of pattern `idx`, compiled as `regex`.
fn groups_of(idx: usize, regex: &Regex) -> &'static Groups {
    GROUPS[idx].get_or_init(|| Groups::of(regex))
}

/// One secret a pattern found: its bytes in the text, and the pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretSpan {
    pub range: Range<usize>,
    pub pattern: usize,
}

impl SecretSpan {
    /// The placeholder that replaces this secret.
    #[must_use]
    pub fn placeholder(&self) -> &'static str {
        replacement_for(self.pattern)
    }
}

/// Whether `secret` holds nothing to hide: blanks alone, escaped ones included
/// (an armor with no body), or placeholders and the blanks between them (a key
/// body whose every line one took), which are the tool's own text, never
/// redacted again.
fn is_hidden(secret: &str) -> bool {
    super::placeholder_regex()
        .split(secret)
        .all(escapes::is_blank)
}

/// The secrets of `text`, ascending and disjoint: every match of every
/// pattern, its `secret` group's bytes when it names one, else the whole
/// match. Overlapping secrets join into one span, named by the pattern whose
/// secret starts first (the earlier pattern on a tie).
#[must_use]
pub fn secret_spans(text: &str) -> Vec<SecretSpan> {
    secret_spans_in(text, ValueForm::Code)
}

/// [`secret_spans`] of a source whose values are written as `form` says.
#[must_use]
pub fn secret_spans_in(text: &str, form: ValueForm) -> Vec<SecretSpan> {
    spans_by(text, form, &mut CACHES.hold())
}

/// [`secret_spans_in`] searched through `search`.
fn spans_by(text: &str, form: ValueForm, search: &mut impl Search) -> Vec<SecretSpan> {
    let mut found: Vec<SecretSpan> = Vec::new();
    let mut candidates = prescan_candidates(text).iter().peekable();
    if candidates.peek().is_none() {
        return found;
    }
    let classes = Classes::of(text);
    let source = text;
    let blanks = LazyCell::new(|| escapes::as_blanks(source));
    for idx in candidates {
        let text = match &*blanks {
            Some(blanks) if !PATTERNS[idx].reads_escapes() => blanks.as_str(),
            _ => source,
        };
        let (regex, cache) = search.search(classes, idx);
        let groups = groups_of(idx, regex);
        let mut keep = |secret: Range<usize>| {
            if !is_hidden(text.get(secret.clone()).unwrap_or_default()) {
                found.push(SecretSpan {
                    range: secret,
                    pattern: idx,
                });
            }
        };
        if groups.secret.is_empty() {
            // Each match is wholly the secret, stepped as the `regex` crate's
            // iterators step: an empty match never repeats where the last one
            // ended.
            let mut matches = Searcher::new(Input::new(text));
            while let Some(hit) = matches.advance(|input| Ok(regex.search_with(cache, input))) {
                keep(hit.range());
            }
        } else {
            let mut captures = regex.create_captures();
            let search = |from, anchored| {
                let input = scan::input(text, from, anchored);
                regex.search_captures_with(cache, &input, &mut captures);
                groups.read(text, &captures, form)
            };
            scan::secrets(text, search, keep);
        }
    }
    found.sort_by_key(|span| (span.range.start, span.pattern));
    let mut joined: Vec<SecretSpan> = Vec::with_capacity(found.len());
    for span in found {
        match joined.last_mut() {
            Some(last) if span.range.start < last.range.end => {
                last.range.end = last.range.end.max(span.range.end);
            }
            _ => joined.push(span),
        }
    }
    joined
}

/// The line breaks a redacted `secret` spanned, each as it was and with the
/// blanks that indent the line it starts, so its replacement keeps the
/// source's lines, line ends and indentation: a key body hides its text, not
/// its layout, and every later line keeps its number.
fn kept_line_breaks(secret: &str) -> String {
    if memchr::memchr2(b'\n', b'\r', secret.as_bytes()).is_none() {
        return String::new();
    }
    let bytes = secret.as_bytes();
    let mut kept = String::new();
    let mut at = 0;
    while at < bytes.len() {
        let len = match bytes[at] {
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => 2,
            b'\r' | b'\n' => 1,
            _ => {
                at += 1;
                continue;
            }
        };
        kept.push_str(secret.get(at..at + len).unwrap_or(""));
        at += len;
        let blanks = bytes[at..]
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count();
        kept.push_str(secret.get(at..at + blanks).unwrap_or(""));
        at += blanks;
    }
    kept
}

pub(crate) struct DetectResult {
    pub sanitized: String,
    pub secrets_detected: Vec<String>,
    /// What `sanitized` replaced of the content, by content byte position.
    pub edits: super::Edits,
}

/// `content` with every secret of [`secret_spans`] replaced by its pattern's
/// placeholder (and the line breaks it spanned); `None` when it holds none,
/// so clean content is never copied.
pub(crate) fn redact(content: &str, form: ValueForm) -> Option<DetectResult> {
    let spans = secret_spans_in(content, form);
    if spans.is_empty() {
        return None;
    }
    let mut sanitized = String::with_capacity(content.len());
    let mut replaced = Vec::with_capacity(spans.len());
    let mut patterns: Vec<usize> = Vec::new();
    let mut from = 0;
    for span in &spans {
        let secret = content.get(span.range.clone()).unwrap_or("");
        let line_breaks = kept_line_breaks(secret);
        let placeholder = span.placeholder();
        sanitized.push_str(content.get(from..span.range.start).unwrap_or(""));
        sanitized.push_str(placeholder);
        sanitized.push_str(&line_breaks);
        replaced.push((span.range.clone(), placeholder.len() + line_breaks.len()));
        from = span.range.end;
        if !patterns.contains(&span.pattern) {
            patterns.push(span.pattern);
        }
    }
    sanitized.push_str(content.get(from..).unwrap_or(""));
    patterns.sort_unstable();
    Some(DetectResult {
        sanitized,
        secrets_detected: patterns
            .into_iter()
            .map(|idx| PATTERNS[idx].name.to_owned())
            .collect(),
        edits: super::Edits::of_pass(replaced),
    })
}

#[cfg(test)]
mod tests;
