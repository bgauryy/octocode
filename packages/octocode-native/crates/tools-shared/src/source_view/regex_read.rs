//! A literal read whose entries no line holds as text, though they hold regex
//! syntax: the entries read as the regex they hold, and the read says so.

use super::extraction::{LineOffsets, pattern_lines};
use super::types::local_fetch_query;
use octocode_contract_types::{LocalFetchQuery, RegexEngine};
use octocode_engine::search::text_pattern::regex_widens;
use std::sync::Arc;

/// Whether an entry of a literal `matchString` that no line holds as text
/// may read as the regex it holds.
#[derive(Clone, Debug, Default)]
pub enum RegexFallback {
    /// Every entry is text: `regexEngine` was sent.
    #[default]
    Off,
    /// `regexEngine` was not sent: an entry no line holds as text, that holds
    /// regex syntax and matches as a Rust regex, reads as one.
    Allowed,
    /// This read is that widened read: each entry it spells as an escaped
    /// text, with the entry as the caller wrote it.
    Read(Arc<[(String, String)]>),
}

impl RegexFallback {
    /// The entry as the caller wrote it, for an entry this read escaped.
    pub(super) fn as_written<'a>(&'a self, entry: &'a str) -> &'a str {
        match self {
            Self::Read(escaped) => escaped
                .iter()
                .find(|(spelled, _)| spelled == entry)
                .map_or(entry, |(_, written)| written),
            _ => entry,
        }
    }
}

/// The read a literal read stands for when entries of it read as regexes.
pub(super) struct Widened {
    /// The same read with every entry spelled for the Rust regex engine: the
    /// regex entries as written, the others escaped.
    pub(super) query: LocalFetchQuery,
    /// Each escaped entry with its escape.
    pub(super) escaped: Arc<[(String, String)]>,
    /// The entries read as regexes, as written.
    pub(super) entries: Vec<String>,
}

impl Widened {
    /// The one warning of the widened read.
    pub(super) fn warning(&self) -> String {
        read_as_regex(&self.entries)
    }
}

/// What a read says of the `entries` it read as regexes.
fn read_as_regex(entries: &[String]) -> String {
    let quoted = entries
        .iter()
        .map(|entry| serde_json::to_string(entry).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(", ");
    let (subject, verb) = if entries.len() == 1 {
        ("it", "reads")
    } else {
        ("they", "read")
    };
    format!(
        "No line holds {quoted} as text; {subject} {verb} as a regex here. regexEngine \"literal\" keeps text only."
    )
}

/// The entries of a literal `matchString` that may read as regexes: `None`
/// for a read of another engine, and for a list with an entry that spans
/// lines.
fn literal_entries(q: &LocalFetchQuery) -> Option<Vec<&str>> {
    if local_fetch_query::matcher(q)?.0 != RegexEngine::Literal {
        return None;
    }
    let entries = local_fetch_query::match_strings(q);
    (!entries.iter().any(|entry| entry.contains(['\n', '\r']))).then_some(entries)
}

/// What a literal read of a streamed source that selected no line stands
/// for: the read of its entries that hold regex syntax, as the regexes they
/// hold. The stream is read again, so it is tried only when no entry hit.
pub struct StreamReading {
    pub query: LocalFetchQuery,
    /// The entries read as regexes, as written.
    entries: Vec<String>,
    /// The entries left as text, which no line holds.
    missed: Vec<String>,
}

impl StreamReading {
    /// `None` when no entry of `q` holds regex syntax.
    pub fn of(q: &LocalFetchQuery) -> Option<Self> {
        let (entries, missed): (Vec<_>, Vec<_>) = literal_entries(q)?
            .into_iter()
            .map(str::to_owned)
            .partition(|entry| holds_regex_syntax(entry));
        if entries.is_empty() {
            return None;
        }
        let query = local_fetch_query::updated(
            q,
            serde_json::json!({"matchString": entries, "regexEngine": "rust"}),
        )
        .ok()?;
        Some(Self {
            query,
            entries,
            missed,
        })
    }

    /// What `read`, the read of this reading, says of it first.
    pub fn disclose(&self, q: &LocalFetchQuery, read: &mut super::LocalFetchResult) {
        let missed =
            super::extraction::unmatched_warning(q, &self.missed, read.masked_spans.unwrap_or(0));
        let said = std::iter::once(read_as_regex(&self.entries)).chain(missed);
        read.warnings.splice(0..0, said);
    }
}

/// Whether `entry` holds regex syntax a writer means as one. Prose and code
/// written as text keep their text meaning: a `.` between characters
/// (`console.log`) and a `*`, `+` or `?` after a plain character or space
/// (`export *`, `a+b`, `what?`) are text. A quantifier counts only after a
/// group, a class, a `.` or an escape (`(ab)+`, `[a-z]*`, `.*`, `\d+`); an
/// anchor, escape, class, alternation or group counts on its own.
fn holds_regex_syntax(entry: &str) -> bool {
    let mut read = String::with_capacity(entry.len());
    let mut escaped = false;
    // Whether the last thing written can take a quantifier as regex syntax.
    let mut quantifiable = false;
    let mut chars = entry.chars().peekable();
    while let Some(c) = chars.next() {
        if escaped {
            escaped = false;
            quantifiable = true;
            read.push(c);
            continue;
        }
        match c {
            '\\' => {
                escaped = true;
                read.push(c);
            }
            '.' if chars
                .peek()
                .is_some_and(|n| matches!(n, '*' | '+' | '?' | '{')) =>
            {
                quantifiable = true;
                read.push(c);
            }
            '.' => {
                quantifiable = false;
                read.push('x');
            }
            '?' if read.ends_with('(') => read.push(c),
            '*' | '+' | '?' | '{' if !quantifiable => read.push(if c == '{' { c } else { 'x' }),
            '*' | '+' | '?' => read.push(c),
            ')' | ']' => {
                quantifiable = true;
                read.push(c);
            }
            _ => {
                quantifiable = false;
                read.push(c);
            }
        }
    }
    regex_widens(&read)
}

/// The regex read of `q` for one `text` and its disclosure, when `text` holds
/// no entry as text but selects a line for an entry read as a regex
/// ([`widened_read`]); `None` otherwise.
pub fn regex_reading(q: &LocalFetchQuery, text: &str) -> Option<(LocalFetchQuery, String)> {
    let widened = widened_read(q, text, &[])?;
    let warning = widened.warning();
    Some((widened.query, warning))
}

/// The widened read of `q`, a literal read that selected nothing for some
/// entries: those no line of `text` holds as text, that hold regex syntax
/// ([`regex_widens`]) and select a line as a Rust regex. `None` when the
/// read is no literal read, an entry spans lines, or no entry qualifies.
pub(super) fn widened_read(
    q: &LocalFetchQuery,
    text: &str,
    written: &[std::ops::Range<usize>],
) -> Option<Widened> {
    let patterns = literal_entries(q)?;
    let as_regex =
        local_fetch_query::updated(q, serde_json::json!({"regexEngine": "rust"})).ok()?;
    let lines = LineOffsets::new(text);
    let selects = |read: &LocalFetchQuery, entry: &str| {
        pattern_lines(read, text, written, &lines, entry).is_ok_and(|hit| !hit.is_empty())
    };
    let mut entries = Vec::new();
    let mut spelled = Vec::with_capacity(patterns.len());
    let mut escaped = Vec::new();
    for entry in &patterns {
        if holds_regex_syntax(entry) && !selects(q, entry) && selects(&as_regex, entry) {
            entries.push((*entry).to_owned());
            spelled.push((*entry).to_owned());
            continue;
        }
        let text_entry = regex::escape(entry);
        if text_entry != *entry {
            escaped.push((text_entry.clone(), (*entry).to_owned()));
        }
        spelled.push(text_entry);
    }
    if entries.is_empty() {
        return None;
    }
    let query = local_fetch_query::updated(
        q,
        serde_json::json!({"matchString": spelled, "regexEngine": "rust"}),
    )
    .ok()?;
    Some(Widened {
        query,
        escaped: escaped.into(),
        entries,
    })
}

#[cfg(test)]
#[path = "regex_read/tests.rs"]
mod tests;
