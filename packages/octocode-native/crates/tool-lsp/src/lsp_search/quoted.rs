//! Values a language server quotes from a file it does not name.
//!
//! A hover is written from whichever file declares the symbol, a diagnostic
//! from the types it compares. A value only that file's text makes secret
//! (the credential's name is there, not here) looks like any other string.
//! So the text is judged with the files the server links to it, and a quoted
//! value none of them shows is hidden where a credential's name can belong
//! to it:
//! - the declaration a hover opens with states a type without the names its
//!   values had, so any value there can be a credential's;
//! - a hover's documentation carries its own labels, and a diagnostic the
//!   lines it is about: a name written there decides.
use super::failure::LspFailure;
use super::render::{items, uri_to_path};
use super::source::SourceCache;
use octocode_contract_types::ErrorCode;
use octocode_lsp::types::LspCodeSnippet;
use octocode_runtime_base::response::paging::push_warnings;
use octocode_runtime_base::security::cut::REDACTED;
use octocode_runtime_base::security::{ContentSecurity, JudgedText, mark_redacted};
use octocode_tools_shared::judged_rows::judged_text;
use serde_json::Value;
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

const UNKNOWN: &str = "Quoted values that can be secrets of another file are hidden: no readable file linked to this answer shows them.";
const UNCHECKED: &str = "The files this text quotes could not all be read or looked up, so it was not fully checked for secrets; quoted values that can be secrets are hidden.";
const ASK_AGAIN: &str = "Ask again to check them.";

/// Whether every file the server links to a text was judged, the worst last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Linked {
    Judged,
    /// A lookup failed, and would again.
    Failed,
    /// A lookup or read that may succeed when asked again did not.
    Unsettled,
}

/// The name asked about where a value's own name is not written.
const ANY_CREDENTIAL: &str = "password";

/// The files one server text is judged with.
pub(super) struct DeclaringFiles<'a> {
    /// The queried file.
    path: &'a str,
    security: &'a ContentSecurity,
    judged: Vec<JudgedText>,
    linked: Linked,
    /// A value the judged files hide was hidden before the row was settled.
    masked: bool,
}

impl<'a> DeclaringFiles<'a> {
    /// The queried file alone.
    pub(super) async fn of(
        path: &'a str,
        sources: &mut SourceCache<'_>,
        security: &'a ContentSecurity,
    ) -> Self {
        let mut files = Self {
            path,
            security,
            judged: Vec::new(),
            linked: Linked::Judged,
            masked: false,
        };
        files.add(path, sources).await;
        files
    }

    /// Adds the file at `path`. One the read policy withholds is never read:
    /// its values stay ones no judged file shows.
    async fn add(&mut self, path: &str, sources: &mut SourceCache<'_>) {
        let place = Path::new(path);
        if self.judged.iter().any(|judged| judged.path() == place) {
            return;
        }
        match sources.get(path).await {
            Some(source) => self
                .judged
                .push(judged_text(&source.content, place, self.security)),
            None if sources.policy().validate_read(place).is_ok() => self.unsettled(),
            None => {}
        }
    }

    /// Adds the files a lookup of the declaration found. A server that does
    /// not offer the lookup has none to give; another failure leaves the text
    /// unchecked, and a cancelled request ends.
    pub(super) async fn add_found(
        &mut self,
        found: Result<Vec<LspCodeSnippet>, LspFailure>,
        sources: &mut SourceCache<'_>,
    ) -> Result<(), LspFailure> {
        match found {
            Ok(found) => {
                for snippet in found {
                    self.add(&uri_to_path(&snippet.uri), sources).await;
                }
            }
            Err(failure) if failure.is_cancelled() => return Err(failure),
            Err(failure) if failure.code == ErrorCode::CapabilityUnavailable => {}
            Err(failure) if failure.retryable => self.unsettled(),
            Err(_) => self.linked = self.linked.max(Linked::Failed),
        }
        Ok(())
    }

    /// A lookup or read did not give a settled answer.
    pub(super) fn unsettled(&mut self) {
        self.linked = Linked::Unsettled;
    }

    /// Whether the row's hover, asked at the zero-based `line`, quotes a
    /// value to hide that no judged file shows.
    pub(super) fn leave_unknown(&self, row: &Value, line: u32) -> bool {
        let mut row = row.clone();
        self.mask_judged(&mut row);
        self.hide_in_hover(&mut row["hover"], line)
    }

    /// Hides in the row's hover what a read of the judged files hides and
    /// every value they leave unknown, and says so.
    pub(super) fn mask_hover(&mut self, row: &mut Value, line: u32) {
        // First: a value a judged file explains is not an unknown one.
        self.masked |= self.mask_judged(row);
        let unknown = self.hide_in_hover(&mut row["hover"], line);
        self.settle(row, unknown);
    }

    /// Hides the unknown values in the messages of `diagnostics`, published
    /// for the queried file (one-based places); whether there were any. The
    /// files their related information names are judged too.
    pub(super) async fn mask_diagnostics(
        &mut self,
        diagnostics: &mut Value,
        sources: &mut SourceCache<'_>,
    ) -> bool {
        let related = items(diagnostics)
            .iter()
            .flat_map(|item| items(&item["relatedInformation"]))
            .filter_map(|related| related.pointer("/location/uri")?.as_str())
            .map(uri_to_path)
            .collect::<BTreeSet<_>>();
        for path in related {
            self.add(&path, sources).await;
        }
        let mut hid = false;
        for item in diagnostics.as_array_mut().into_iter().flatten() {
            self.masked |= self.mask_judged(item);
            let place = item
                .get("line")
                .and_then(Value::as_u64)
                .zip(super::locations::place_last_line(item));
            let reported = place.and_then(|(first, last)| self.lines(first, last));
            hid |= each_string(item, &mut |text| {
                let names = match reported {
                    Some(lines) => names_in(&[text, lines]),
                    None => vec![ANY_CREDENTIAL.to_owned()],
                };
                self.without_unknown(text, Quoting::Code, |_| &names)
            });
        }
        hid
    }

    /// Hides in `row` what a read of the judged files hides, and states what
    /// was hidden (`unknown`: a value no judged file shows).
    pub(super) fn settle(&self, row: &mut Value, unknown: bool) {
        if self.mask_judged(row) || self.masked || unknown {
            mark_redacted(row);
        }
        let said = match self.linked {
            Linked::Unsettled => Some(format!("{UNCHECKED} {ASK_AGAIN}")),
            Linked::Failed => Some(UNCHECKED.to_owned()),
            Linked::Judged => unknown.then(|| UNKNOWN.to_owned()),
        };
        push_warnings(row, said);
    }

    /// Hides in `value` what a read of the judged files hides; whether it hid
    /// any.
    fn mask_judged(&self, value: &mut Value) -> bool {
        self.judged
            .iter()
            .fold(false, |masked, judged| masked | judged.mask_row(value))
    }

    /// The queried file's one-based lines `first` to `last`.
    fn lines(&self, first: u64, last: u64) -> Option<&str> {
        let source = self
            .judged
            .iter()
            .find(|judged| judged.path() == Path::new(self.path))?
            .raw();
        let first = usize::try_from(first.checked_sub(1)?).ok()?;
        let last = usize::try_from(last).ok()?;
        let start = |line: usize| match line {
            0 => Some(0),
            _ => source
                .match_indices('\n')
                .nth(line - 1)
                .map(|(at, _)| at + 1),
        };
        source.get(start(first)?..start(last).unwrap_or(source.len()))
    }

    fn hide_in_hover(&self, hover: &mut Value, line: u32) -> bool {
        let line = u64::from(line) + 1;
        let line = self.lines(line, line).unwrap_or_default();
        let any = [ANY_CREDENTIAL.to_owned()];
        each_string(hover, &mut |text| {
            let declared = declaration(text);
            let names = names_in(&[text, line]);
            self.without_unknown(text, Quoting::Text, |at| {
                if declared.iter().any(|part| part.contains(&at)) {
                    &any
                } else {
                    &names
                }
            })
        })
    }

    /// `text` with each quoted value to hide replaced; `None` when it quotes
    /// none. `names` are the names that can label the value at a place.
    /// After a value that stays, its closing quote may open the next: a stray
    /// quote in prose must not pair off the ones after it.
    fn without_unknown<'n>(
        &self,
        text: &str,
        quoting: Quoting,
        names: impl Fn(usize) -> &'n [String],
    ) -> Option<String> {
        // A Rust `'` opens a character or a lifetime, never a string.
        let single = Path::new(self.path)
            .extension()
            .is_none_or(|extension| extension != "rs");
        let mut clean = String::new();
        let (mut kept, mut from) = (0, 0);
        while let Some(at) = next_quote(text, from, single) {
            let quote = part(text, at..=at);
            let end = closing(text, at + 1, quote);
            let value = part(text, at + 1..end);
            // `"name":` is a key, not a value.
            let key = part(text, end..).starts_with(&format!("{quote}:"));
            let code = matches!(quoting, Quoting::Code) && holds_strings(value, quote);
            let hidden = (!key && !code)
                .then(|| self.unknown_value(value, quote, names(at)))
                .flatten();
            if let Some(hidden) = hidden {
                clean.push_str(part(text, kept..=at));
                clean.push_str(&hidden);
                kept = end;
                from = (end + 1).min(text.len());
            } else {
                from = at + 1;
            }
        }
        (kept > 0).then(|| clean + part(text, kept..))
    }

    /// What `value`, written between two `quote`s, shows as when no judged
    /// file shows it so and one of `names` beside it would hide it.
    fn unknown_value(&self, value: &str, quote: &str, names: &[String]) -> Option<String> {
        if !value.contains(char::is_alphanumeric) || self.shows(value) {
            return None;
        }
        // One scan, a line per name.
        let labelled = names
            .iter()
            .map(|name| format!("{name} = {quote}{value}{quote}\n"))
            .collect::<String>();
        let clean = self.security.sanitize_leaf(&labelled)?;
        let shown = names.iter().zip(clean.lines()).find_map(|(name, line)| {
            let shown = line
                .strip_prefix(&format!("{name} = {quote}"))?
                .strip_suffix(quote)?;
            (shown != value).then(|| shown.to_owned())
        });
        Some(shown.unwrap_or_else(|| REDACTED.to_owned()))
    }

    /// Whether a read of a judged file shows `value` as a quoted string, as
    /// written or with the escapes a markdown hover adds (`a\_b`).
    fn shows(&self, value: &str) -> bool {
        let quoted = [value, &unescaped(value)]
            .into_iter()
            .flat_map(|value| ["\"", "'", "`"].map(|quote| format!("{quote}{value}{quote}")))
            .collect::<Vec<_>>();
        self.judged.iter().any(|judged| {
            let shown = judged.redaction().map_or(judged.raw(), |(clean, _)| clean);
            quoted.iter().any(|value| shown.contains(value))
        })
    }
}

/// The bytes `at` of `text`: empty where they are no piece of it, so a wrong
/// position shows less and never panics.
fn part(text: &str, at: impl std::slice::SliceIndex<str, Output = str>) -> &str {
    text.get(at).unwrap_or_default()
}

/// What a quote in a server's text holds.
#[derive(Clone, Copy)]
enum Quoting {
    /// A value.
    Text,
    /// A value, or the code of a type (`'"a" | "b"'`): its own strings are
    /// the values then.
    Code,
}

/// Rewrites every string below `value`; whether any changed.
fn each_string(value: &mut Value, rewrite: &mut impl FnMut(&str) -> Option<String>) -> bool {
    match value {
        Value::String(text) => match rewrite(text) {
            Some(clean) => {
                *text = clean;
                true
            }
            None => false,
        },
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |hid, item| hid | each_string(item, rewrite)),
        Value::Object(fields) => fields
            .values_mut()
            .fold(false, |hid, field| hid | each_string(field, rewrite)),
        _ => false,
    }
}

/// The parts of a hover that state the declaration: the code blocks it opens
/// with, and one that ends it after a rule (clangd). All of a hover that
/// marks neither. A block anywhere else belongs to the documentation.
fn declaration(text: &str) -> Vec<Range<usize>> {
    const FENCE: &str = "```";
    const RULE: &str = "\n---";
    let mut parts = Vec::new();
    let mut from = 0;
    loop {
        let start = text.len() - part(text, from..).trim_start().len();
        if !part(text, start..).starts_with(FENCE) {
            break;
        }
        let body = start + FENCE.len();
        let end = part(text, body..)
            .find("\n```")
            .map_or(text.len(), |at| body + at + 1 + FENCE.len());
        parts.push(start..end);
        from = end;
    }
    let last = text.rfind(RULE).filter(|at| {
        let after = part(text, at + RULE.len()..).trim();
        after.starts_with(FENCE) && after.ends_with(FENCE) && after.matches(FENCE).count() == 2
    });
    parts.extend(last.map(|at| at..text.len()));
    if parts.is_empty() {
        parts.push(0..text.len());
    }
    parts
}

/// The names `texts` write, each once.
fn names_in(texts: &[&str]) -> Vec<String> {
    let mut names = BTreeSet::new();
    for text in texts {
        names.extend(
            unescaped(text)
                .split(|character: char| {
                    !(character.is_alphanumeric() || matches!(character, '_' | '$' | '-'))
                })
                .filter(|name| name.contains(char::is_alphabetic))
                .map(str::to_owned),
        );
    }
    names.into_iter().collect()
}

/// Whether `value` is code with strings of its own: every quote of the other
/// kind in it stands apart from the words around the string it opens or
/// closes (`{ type: "a" }`, not `ab"cd`).
fn holds_strings(value: &str, quote: &str) -> bool {
    let other = if quote == "\"" { '\'' } else { '"' };
    let marks = value
        .match_indices(other)
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    !marks.is_empty()
        && marks.len().is_multiple_of(2)
        && marks.iter().enumerate().all(|(index, at)| {
            if index.is_multiple_of(2) {
                !part(value, ..*at).ends_with(char::is_alphanumeric)
            } else {
                !part(value, at + 1..).starts_with(char::is_alphanumeric)
            }
        })
}

/// The next quote of `text` from `from` that can open a value: a `"`, or,
/// where `single` quotes do, a `'` that is not an apostrophe inside a word.
fn next_quote(text: &str, from: usize, single: bool) -> Option<usize> {
    part(text, from..)
        .match_indices(['"', '\''])
        .map(|(at, quote)| (from + at, quote))
        .find(|(at, quote)| {
            *quote == "\"" || (single && !part(text, ..*at).ends_with(char::is_alphanumeric))
        })
        .map(|(at, _)| at)
}

/// `value` without the backslashes that escape punctuation.
fn unescaped(value: &str) -> String {
    let mut plain = String::with_capacity(value.len());
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        let escapes =
            character == '\\' && characters.peek().is_some_and(char::is_ascii_punctuation);
        if !escapes {
            plain.push(character);
        } else if let Some(next) = characters.next() {
            plain.push(next);
        }
    }
    plain
}

/// Where the value that starts at `from` ends: at its unescaped closing
/// `quote`, else at the end of its line (a text that was cut off).
fn closing(text: &str, from: usize, quote: &str) -> usize {
    let mut escaped = false;
    for (at, character) in part(text, from..).char_indices() {
        match character {
            '\n' => return from + at,
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if part(text, from + at..).starts_with(quote) => return from + at,
            _ => {}
        }
    }
    text.len()
}
