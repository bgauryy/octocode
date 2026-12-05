//! Secret detection by the known-format list ([`PATTERNS`]): every match of a
//! pattern hides its secret part, and nothing else is judged.
//!
//! One literal prescan ([`prescan`]) picks the patterns a text can match, so a
//! text that holds none of their literals runs no regex. Each candidate then
//! runs over the whole text once, in linear time, however long the text is:
//! no window edge can cut a value. It runs in the cheapest compiled form that
//! answers exactly for the text, through the searching thread's own handle
//! ([`regex_forms`]). The matched secrets of every pattern are
//! joined into one ordered set of byte ranges ([`secret_spans`]), and each
//! range becomes its pattern's placeholder; the text around it stays byte for
//! byte.

use super::patterns::PATTERNS;
use std::ops::Range;
use std::sync::LazyLock;

mod long_line;
mod prescan;
mod regex_forms;
mod request;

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
use regex_forms::{Classes, with_handles};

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

/// Capture group name of a label's bare (unquoted) value. In a source that
/// is not a config file a bare word after a label is an identifier, never a
/// value ([`ValueForm::Code`]).
const BARE_GROUP: &str = "secret_bare";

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

/// The capture groups of `regex` that name a match's secret: one per branch
/// of an alternation (`secret`, `secret_…`).
fn secret_groups(regex: &regex::Regex) -> Vec<usize> {
    regex
        .capture_names()
        .enumerate()
        .filter(|(_, name)| name.is_some_and(|name| name.starts_with(SECRET_GROUP)))
        .map(|(index, _)| index)
        .collect()
}

/// The capture groups of `regex` that take a label's bare value.
fn bare_groups(regex: &regex::Regex) -> Vec<usize> {
    regex
        .capture_names()
        .enumerate()
        .filter(|(_, name)| *name == Some(BARE_GROUP))
        .map(|(index, _)| index)
        .collect()
}

/// Capture group name (or its prefix, one per branch of an alternation)
/// marking a branch whose value only stands for a secret (an interpolation,
/// a template placeholder): a match through it hides nothing.
const TEMPLATE_GROUP: &str = "template";

/// The capture groups of `regex` that mark a template branch.
fn template_groups(regex: &regex::Regex) -> Vec<usize> {
    regex
        .capture_names()
        .enumerate()
        .filter(|(_, name)| name.is_some_and(|name| name.starts_with(TEMPLATE_GROUP)))
        .map(|(index, _)| index)
        .collect()
}

/// The capture groups a pattern's matches are read by.
struct Groups {
    /// [`secret_groups`].
    secret: Vec<usize>,
    /// [`bare_groups`].
    bare: Vec<usize>,
    /// [`template_groups`].
    template: Vec<usize>,
}

/// Each pattern's [`Groups`], read once: both compiled forms of a pattern
/// differ only in their classes, so they number their groups alike.
static GROUPS: LazyLock<Vec<std::sync::OnceLock<Groups>>> = LazyLock::new(|| {
    (0..PATTERNS.len())
        .map(|_| std::sync::OnceLock::new())
        .collect()
});

/// The [`Groups`] of pattern `idx`, compiled as `regex`.
fn groups_of(idx: usize, regex: &regex::Regex) -> &'static Groups {
    GROUPS[idx].get_or_init(|| Groups {
        secret: secret_groups(regex),
        bare: bare_groups(regex),
        template: template_groups(regex),
    })
}

/// The secret of one match of a pattern whose secret groups are `groups`:
/// the first of them that took part, else the whole match; none when the
/// match went through its `template` branch.
fn secret_of<'h>(
    captures: &regex::Captures<'h>,
    groups: &[usize],
    templates: &[usize],
) -> Option<regex::Match<'h>> {
    if templates.iter().any(|&group| captures.get(group).is_some()) {
        return None;
    }
    groups
        .iter()
        .find_map(|&group| captures.get(group))
        .or_else(|| captures.get(0))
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

/// Whether `secret` is hidden already: it holds a placeholder, and nothing
/// but placeholders and blanks (a key body whose every line a placeholder
/// took). Such a match is the tool's own text, never redacted again.
fn is_hidden(secret: &str) -> bool {
    let placeholders = super::placeholder_regex();
    placeholders.is_match(secret)
        && placeholders
            .split(secret)
            .all(|rest| rest.bytes().all(|byte| byte.is_ascii_whitespace()))
}

/// The secrets of `text`, ascending and disjoint: every match of every
/// pattern, its `secret` group's bytes when it names one, else the whole
/// match (`secret_of`). Overlapping secrets join into one span, named by the pattern whose
/// secret starts first (the earlier pattern on a tie).
#[must_use]
pub fn secret_spans(text: &str) -> Vec<SecretSpan> {
    secret_spans_in(text, ValueForm::Code)
}

/// [`secret_spans`] of a source whose values are written as `form` says.
#[must_use]
pub fn secret_spans_in(text: &str, form: ValueForm) -> Vec<SecretSpan> {
    with_handles(|handles| spans_by(text, form, handles))
}

/// [`secret_spans_in`] searched through `handles`.
fn spans_by(text: &str, form: ValueForm, handles: &mut regex_forms::Handles) -> Vec<SecretSpan> {
    let mut found: Vec<SecretSpan> = Vec::new();
    let mut candidates = prescan_candidates(text).iter().peekable();
    if candidates.peek().is_none() {
        return found;
    }
    let classes = Classes::of(text);
    {
        for idx in candidates {
            let regex = handles.regex(classes, idx);
            let Groups {
                secret: groups,
                bare,
                template: templates,
            } = groups_of(idx, regex);
            let mut keep = |secret: regex::Match<'_>| {
                if !secret.is_empty() && !is_hidden(secret.as_str()) {
                    found.push(SecretSpan {
                        range: secret.range(),
                        pattern: idx,
                    });
                }
            };
            if groups.is_empty() {
                regex.find_iter(text).for_each(&mut keep);
            } else {
                // A bare value is a value only in a config file.
                let bare: &[usize] = if form == ValueForm::Code { bare } else { &[] };
                for captures in regex.captures_iter(text) {
                    if bare.iter().any(|&group| captures.get(group).is_some()) {
                        continue;
                    }
                    if let Some(secret) = secret_of(&captures, groups, templates) {
                        keep(secret);
                    }
                }
            }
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
