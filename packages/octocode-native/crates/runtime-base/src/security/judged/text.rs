//! One source judged whole, and every fragment a tool shows of it.
//!
//! The rule: a source's redaction is decided once, over its whole text with
//! its path (the pass localFetch serves: [`ContentSecurity::sanitize_text`],
//! which hides key blocks line by line first). A tool that returns text of that
//! source (a search row, an AST node, an LSP snippet, a graph fact) cuts it
//! from the [`JudgedText`] by position and never judges the fragment alone:
//! alone, a value whose secrecy comes from a key on another line reads as
//! data, and ordinary code reads as configuration. Position decides, never
//! text ([`crate::security::cut`]).
//!
//! A request keeps each source it judged ([`JudgedFiles`]), so many rows of
//! one file cost one scan, and the texts it showed, so the output gate honors
//! them as judged ([`super::JudgedLeaves::shown`]).
use crate::security::ContentSecurity;
use crate::security::cut::{REDACTED, rendered};
use octocode_engine::digest::sha256_digest;
use octocode_security::Edits;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Characters of a redacted value from which [`JudgedText::scrubbed`]
/// replaces it wherever it occurs: the length the output gate propagates a
/// redacted value from (shorter ones are too generic to be the same secret
/// wherever their letters recur).
const SCRUBBED_ANYWHERE: usize = 8;

/// `clean`, what a line-keeping pass made of `raw`, with every other place
/// that shows a value the pass replaced hidden too; `None` when there is none.
/// For text about to be shown: a kept judgment does not hold it.
pub fn hide_repeats(raw: &str, clean: &str) -> Option<String> {
    repeats_hidden(raw, clean).map(|(shown, _)| shown)
}

/// [`hide_repeats`], with its edits of `clean`.
fn repeats_hidden(raw: &str, clean: &str) -> Option<(String, Edits)> {
    let mut values = Vec::new();
    crate::security::walk::redacted_values(raw, clean, &mut values);
    values.sort_by(|a, b| a.0.cmp(&b.0));
    values.dedup_by(|a, b| a.0 == b.0);
    let places = octocode_security::repeats(clean, &values);
    if places.is_empty() {
        return None;
    }
    let mut shown = String::with_capacity(clean.len());
    let mut from = 0;
    for (at, placeholder) in &places {
        shown.push_str(clean.get(from..at.start)?);
        shown.push_str(placeholder);
        from = at.end;
    }
    shown.push_str(clean.get(from..)?);
    let edits = Edits::of_pass(places.into_iter().map(|(at, text)| (at, text.len())));
    Some((shown, edits))
}

/// Byte offsets each line of a text starts at, and the text's length.
struct LineStarts(Vec<usize>, usize);

impl LineStarts {
    fn of(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|at| at + 1));
        if starts.last() == Some(&text.len()) && starts.len() > 1 {
            starts.pop();
        }
        Self(starts, text.len())
    }

    /// Bytes of the 1-based lines `first..first + count`, line breaks between
    /// them included, the last one's left out.
    fn span(&self, text: &str, first: usize, count: usize) -> Option<Range<usize>> {
        let start = *self.0.get(first.checked_sub(1)?)?;
        let last = (first - 1 + count.max(1)).min(self.0.len());
        let end = self.0.get(last).copied().unwrap_or(self.1);
        let body = text.get(start..end)?;
        let body = body.strip_suffix('\n').unwrap_or(body);
        let body = body.strip_suffix('\r').unwrap_or(body);
        Some(start..start + body.len())
    }

    /// The 1-based line holding byte `at`.
    fn line_of(&self, at: usize) -> usize {
        self.0.partition_point(|start| *start <= at).max(1)
    }
}

/// The line starts of `clean`, the text a pass made of `raw`, when it kept the
/// line count: line N of one is then line N of the other.
fn aligned_lines(raw: &str, clean: &str) -> Option<LineStarts> {
    let lines = |text: &str| text.split_inclusive('\n').count();
    (lines(clean) == lines(raw)).then(|| LineStarts::of(clean))
}

/// A source's decoded text judged whole at its path: what the pass replaced,
/// by position. The only source of fragments a redacting tool shows of that
/// source.
pub struct JudgedText {
    path: PathBuf,
    raw: String,
    raw_lines: LineStarts,
    /// The text the pass made of `raw` and what it replaced by position;
    /// `None` when it replaced nothing. The line starts of that text when it
    /// keeps the line count (it is then the text localFetch serves, line for
    /// line); `None` for a pass that joined lines, whose lines are shown by
    /// position instead.
    redacted: Option<(String, Edits, Option<LineStarts>)>,
}

/// What the whole-source pass made of a text it changed.
pub struct WholePass {
    /// The text a read of the source serves.
    pub clean: String,
    /// What the pass replaced of the source, by position.
    pub edits: Edits,
    /// `clean` is the scanner's own text of the source's key-block-redacted
    /// text ([`ContentSecurity::sanitize_text`]); `false` for a pass that
    /// changed the text without saying where, whose every line is withheld
    /// instead.
    pub scanned: bool,
}

impl JudgedText {
    /// `raw` (a source's decoded text, the one its tool's positions count)
    /// judged whole as the file at `path`. A pass that changed the text
    /// without saying where withholds every line, as a read does
    /// ([`crate::security::scan::redact_lines`]).
    pub fn judge(raw: &str, path: &Path, security: &ContentSecurity) -> Self {
        // A withheld text keeps the line count too ([`aligned_lines`]).
        let redacted = Self::pass(raw, path, security).map(|pass| {
            let starts = aligned_lines(raw, &pass.clean);
            (pass.clean, pass.edits, starts)
        });
        Self {
            path: path.to_path_buf(),
            raw_lines: LineStarts::of(raw),
            raw: raw.to_owned(),
            redacted,
        }
    }

    /// The whole-source pass over `raw` as the file at `path`: the one scan
    /// a judgment costs. `None` when it replaced nothing.
    pub fn pass(raw: &str, path: &Path, security: &ContentSecurity) -> Option<WholePass> {
        #[cfg(any(test, feature = "test-support"))]
        JUDGED_BYTES.with(|judged| judged.set(judged.get() + raw.len()));
        // The read's judgment hides key blocks line by line first
        // ([`ContentSecurity::sanitize_text`]).
        let scanned = security.sanitize_text(raw, Some(path));
        let changed = scanned.has_secrets || scanned.content != raw;
        changed.then(|| {
            let edits = scanned.edits;
            if edits.is_empty() {
                let clean = crate::security::scan::withheld_lines(raw);
                let edits = Edits::of_pass([(0..raw.len(), clean.len())]);
                return WholePass {
                    clean,
                    edits,
                    scanned: false,
                };
            }
            WholePass {
                clean: scanned.content.into_owned(),
                edits,
                scanned: true,
            }
        })
    }

    /// What the pass made of the source: the text a read serves and what it
    /// replaced by position; `None` when it replaced nothing. A stored scan
    /// keeps it for its later pages ([`Self::judged_as`]).
    pub fn redaction(&self) -> Option<(&str, &Edits)> {
        let (clean, edits, _) = self.redacted.as_ref()?;
        Some((clean, edits))
    }

    /// `raw` as the file at `path`, judged by a pass a caller kept the
    /// outcome of ([`Self::redaction`]) for this exact text and path: no scan
    /// runs again.
    pub fn judged_as(raw: &str, path: &Path, redaction: Option<(&str, &Edits)>) -> Self {
        Self {
            path: path.to_path_buf(),
            raw_lines: LineStarts::of(raw),
            raw: raw.to_owned(),
            redacted: redaction
                .map(|(clean, edits)| (clean.to_owned(), edits.clone(), aligned_lines(raw, clean))),
        }
    }

    /// This judgment with the repeats of what it replaced hidden too
    /// ([`hide_repeats`]), for the rows about to be shown; `None` when the
    /// source repeats none.
    pub fn with_repeats(&self) -> Option<Self> {
        let (clean, edits, _) = self.redacted.as_ref()?;
        let (shown, repeats) = repeats_hidden(&self.raw, clean)?;
        Some(Self::judged_as(
            &self.raw,
            &self.path,
            Some((&shown, &edits.then(&repeats))),
        ))
    }

    /// Bytes this judgment holds, for a store that keeps it.
    pub fn weight(&self) -> usize {
        let starts = |lines: &LineStarts| lines.0.len() * std::mem::size_of::<usize>();
        let redacted = self.redacted.as_ref().map_or(0, |(clean, edits, lines)| {
            clean.len() + edits.heap_bytes() + lines.as_ref().map_or(0, starts)
        });
        std::mem::size_of::<Self>()
            + self.path.as_os_str().len()
            + self.raw.len()
            + starts(&self.raw_lines)
            + redacted
    }

    /// The path this source was judged at.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The decoded text positions count.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Whether the pass replaced anything of the source.
    pub fn is_redacted(&self) -> bool {
        self.redacted.is_some()
    }

    /// The source bytes of the 1-based lines `first..first + count`, without
    /// the last one's line break; `None` past the end.
    pub fn line_span(&self, first: usize, count: usize) -> Option<Range<usize>> {
        self.raw_lines.span(&self.raw, first, count)
    }

    /// The 1-based lines `first..first + count` as a read of the source
    /// serves them (the last one's line break left out); `None` past the end.
    /// Where the pass joined lines, each replaced run those lines hold is
    /// shown by position ([`Self::cut`]).
    pub fn lines(&self, first: usize, count: usize) -> Option<Cow<'_, str>> {
        let span = self.line_span(first, count)?;
        match &self.redacted {
            None => self.raw.get(span).map(Cow::Borrowed),
            Some((clean, _, Some(starts))) => clean
                .get(starts.span(clean, first, count)?)
                .map(Cow::Borrowed),
            Some((clean, edits, None)) => {
                let text = self.raw.get(span.clone())?;
                if !edits.overlaps(&span) {
                    return Some(Cow::Borrowed(text));
                }
                Some(Cow::Owned(rendered(
                    edits.runs(clean),
                    text,
                    &span,
                    &span,
                    |at| self.raw.get(at),
                )))
            }
        }
    }

    /// Whether source bytes `range` hold any byte the pass replaced.
    pub fn exposes(&self, range: &Range<usize>) -> bool {
        self.redacted
            .as_ref()
            .is_some_and(|(_, edits, _)| edits.overlaps(range))
    }

    /// Whether bytes `range` of the 1-based `line` as a read serves it
    /// ([`Self::lines`]) hold text the pass wrote in place of the source's.
    /// A pass that joined lines shows them by position: then any replaced
    /// byte of the line counts.
    pub fn writes_in_line(&self, line: usize, range: &Range<usize>) -> bool {
        match &self.redacted {
            None => false,
            Some((clean, edits, Some(starts))) => {
                starts.span(clean, line, 1).is_some_and(|served| {
                    let at = served.start + range.start..served.start + range.end;
                    edits
                        .outputs()
                        .any(|written| written.start < at.end && at.start < written.end)
                })
            }
            Some((_, _, None)) => self
                .line_span(line, 1)
                .is_some_and(|source| self.exposes(&source)),
        }
    }

    /// The byte ranges of the 1-based `line` as a read serves it
    /// ([`Self::lines`]) that hold text the pass wrote in place of the
    /// source's (ascending, disjoint): the pass's own outputs there. A pass
    /// that joined lines shows them by position: then the whole line counts.
    pub fn written_in_line(&self, line: usize) -> Vec<Range<usize>> {
        match &self.redacted {
            None => Vec::new(),
            Some((clean, edits, Some(starts))) => {
                starts.span(clean, line, 1).map_or_else(Vec::new, |served| {
                    edits
                        .outputs()
                        .filter(|written| written.start < served.end && served.start < written.end)
                        .map(|written| {
                            written.start.max(served.start) - served.start
                                ..written.end.min(served.end) - served.start
                        })
                        .filter(|written| !written.is_empty())
                        .collect()
                })
            }
            Some((_, _, None)) => self
                .lines(line, 1)
                .map(|served| std::iter::once(0..served.len()).collect())
                .unwrap_or_default(),
        }
    }

    /// The placeholder the pass wrote for what it replaced of source bytes
    /// `range`, when every run it replaced there states that one and no
    /// other: what a row that is some of those bytes, at no place of its own
    /// (a span an earlier stage already hid), shows in their place, as a
    /// read of them does. `None` when the runs state several, or one states
    /// none.
    pub fn one_placeholder(&self, range: &Range<usize>) -> Option<&str> {
        let (clean, edits, _) = self.redacted.as_ref()?;
        let mut stated = None;
        for (run, replacement) in edits.runs(clean) {
            if run.end <= range.start || range.end <= run.start {
                continue;
            }
            let mut found = octocode_security::placeholder_regex()
                .find_iter(replacement)
                .map(|placeholder| placeholder.as_str())
                .peekable();
            found.peek()?;
            for placeholder in found {
                if *stated.get_or_insert(placeholder) != placeholder {
                    return None;
                }
            }
        }
        stated
    }

    /// What a tool shows of source bytes `range`: the bytes themselves where
    /// the pass replaced none of them; whole lines as a read serves them; any
    /// other cut with each replaced run it reaches shown as its placeholder.
    /// A range that is not the source's bytes shows nothing of it.
    pub fn cut(&self, range: Range<usize>) -> Cow<'_, str> {
        let Some(text) = self.raw.get(range.clone()) else {
            return Cow::Borrowed(REDACTED);
        };
        let Some((clean, edits, _)) = &self.redacted else {
            return Cow::Borrowed(text);
        };
        if !edits.overlaps(&range) {
            return Cow::Borrowed(text);
        }
        let first = self.raw_lines.line_of(range.start);
        let last = self
            .raw_lines
            .line_of(range.end.saturating_sub(1).max(range.start));
        let bound = self
            .line_span(first, last - first + 1)
            .unwrap_or_else(|| range.clone());
        if bound == range
            && let Some(lines) = self.lines(first, last - first + 1)
        {
            return lines;
        }
        Cow::Owned(rendered(edits.runs(clean), text, &range, &bound, |at| {
            self.raw.get(at)
        }))
    }

    /// `text`, a fact a tool derived from this source with no place of its
    /// own (a name stored at build time, a string a server computed), with
    /// every value the pass replaced shown as its placeholder; `None` when
    /// it holds none. A value that spans lines is also replaced line by line,
    /// so a fact holding some lines of a key block shows none of them. A
    /// value of [`SCRUBBED_ANYWHERE`] characters or more is replaced wherever
    /// it occurs; a shorter one only where it stands as a whole token, so a
    /// short secret does not blank the identifiers that contain its letters.
    pub fn scrubbed(&self, text: &str) -> Option<String> {
        scrubbed_by(&self.scrubbed_values()?, text)
    }

    /// The values [`Self::scrubbed`] replaces, each with its placeholder,
    /// longest first so a value never leaves the tail of a longer one;
    /// `None` when the pass replaced nothing.
    fn scrubbed_values(&self) -> Option<Vec<(&str, &str)>> {
        let (clean, edits, _) = self.redacted.as_ref()?;
        let mut values = edits
            .runs(clean)
            .filter_map(|(at, placeholder)| {
                let value = self.raw.get(at)?;
                let placeholder = if placeholder.trim().is_empty() {
                    REDACTED
                } else {
                    placeholder
                };
                Some(
                    std::iter::once(value)
                        .chain(value.lines().filter(|_| value.contains('\n')))
                        .map(str::trim)
                        .filter(|value| value.chars().any(char::is_alphanumeric))
                        .map(move |value| (value, placeholder)),
                )
            })
            .flatten()
            .collect::<Vec<_>>();
        values.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(b.0)));
        values.dedup_by(|a, b| a.0 == b.0);
        Some(values)
    }

    /// [`Self::scrubbed`] of the text a row shows of this source, in place:
    /// the row was matched on the source as written, and shows what this
    /// judgment hides as its placeholder. Whether any text changed. A value
    /// is hidden wherever the row shows it, except where the row names a
    /// place or a call ([`PLACES`]): replacing a word there would break the
    /// path, and the output gate judges it as any row's.
    pub fn mask_row(&self, row: &mut serde_json::Value) -> bool {
        let Some(values) = self.scrubbed_values() else {
            return false;
        };
        each_text(row, Shown::default(), &mut |text, _| {
            scrubbed_by(&values, text)
                .map(|shown| *text = shown)
                .is_some()
        })
    }

    /// Mask a single string `text` originating from 1-based lines
    /// `first_line..=last_line` of this judged source using span-overlap
    /// detection in addition to whole-value scrubbing.
    ///
    /// Closes secret substring leaks caused by clipped long lines
    /// (`head_of_long`, trailing `...`/`…`) or AST sub-node captures that hold
    /// only a prefix/fragment of a redacted value. Returns `Some(masked)` when
    /// `text` was changed.
    pub fn mask_text_for_lines(
        &self,
        text: &str,
        first_line: usize,
        last_line: usize,
    ) -> Option<String> {
        let values = self.scrubbed_values()?;
        let count = last_line.saturating_sub(first_line).saturating_add(1);
        let span = self.line_span(first_line, count)?;
        if !self.exposes(&span) {
            return scrubbed_by(&values, text);
        }
        let prefix_len = line_label(text);
        let (prefix, rest) = text.split_at(prefix_len);
        let (body, clip_suffix) = if let Some(stripped) = rest.strip_suffix("...") {
            (stripped, "...")
        } else if let Some(stripped) = rest.strip_suffix('…') {
            (stripped, "…")
        } else {
            (rest, "")
        };
        if body.is_empty() {
            return None;
        }
        // If the exact body already appears inside the redacted served lines,
        // it contains zero secret bytes (e.g. an innocent identifier captured
        // on the same line as a secret).
        if let Some(served_lines) = self.lines(first_line, count)
            && served_lines.contains(body)
        {
            return scrubbed_by(&values, text);
        }
        // Locate `body` in the raw source lines: if its byte range overlaps
        // any redacted edit run, render that exact range through `self.cut`
        // so clipped prefixes and sub-node captures get exact placeholders.
        if let Some(raw_slice) = self.raw.get(span.clone())
            && let Some(rel) = raw_slice.find(body)
        {
            let abs = (span.start + rel)..(span.start + rel + body.len());
            if self.exposes(&abs) {
                let masked = self.cut(abs);
                let mut out =
                    String::with_capacity(prefix.len() + masked.len() + clip_suffix.len());
                out.push_str(prefix);
                out.push_str(&masked);
                out.push_str(clip_suffix);
                if out != text {
                    return Some(out);
                }
            }
        }
        // Whole-value scrubbing as second pass.
        if let Some(scrubbed) = scrubbed_by(&values, text) {
            return Some(scrubbed);
        }
        // Fail-closed check for fragments of secrets on exposed lines (e.g.
        // whitespace-normalized or multi-line clipped fragments that no longer
        // match `raw_slice` verbatim).
        if let Some((clean, edits, _)) = &self.redacted {
            for (run, _) in edits.runs(clean) {
                if run.end <= span.start || span.end <= run.start {
                    continue;
                }
                let Some(secret) = self.raw.get(run) else {
                    continue;
                };
                if has_secret_fragment_overlap(body, secret) {
                    let placeholder = self.one_placeholder(&span).unwrap_or(REDACTED);
                    let mut out =
                        String::with_capacity(prefix.len() + placeholder.len() + clip_suffix.len());
                    out.push_str(prefix);
                    out.push_str(placeholder);
                    out.push_str(clip_suffix);
                    return Some(out);
                }
            }
        }
        None
    }

    /// Span-aware version of [`Self::mask_row`]: tracks enclosing `(line,
    /// endLine)` or listed `line:` labels as it walks `row` so clipped long
    /// lines and sub-node captures overlapping a redacted span are masked
    /// even when the full secret string is not present verbatim.
    pub fn mask_row_spans(&self, row: &mut serde_json::Value) -> bool {
        let Some(values) = self.scrubbed_values() else {
            return false;
        };
        mask_value_with_spans(self, &values, row, Shown::default(), None)
    }
}

/// Whether `body` contains a non-trivial prefix/suffix/substring (`>= 4` chars)
/// of `secret` (used as a fail-closed fallback on lines known to contain a
/// redacted span when `body` did not match `served_lines` or `raw_slice`).
fn has_secret_fragment_overlap(body: &str, secret: &str) -> bool {
    let secret_trimmed = secret.trim();
    if secret_trimmed.len() < 4 || body.len() < 4 {
        return false;
    }
    if body.contains(secret_trimmed) || secret_trimmed.contains(body.trim()) {
        return true;
    }
    // Check if `body` ends with a prefix of `secret` (clipped tail) or starts
    // with a suffix of `secret` (clipped head).
    let min_overlap = 4usize;
    let max_overlap = body.len().min(secret_trimmed.len());
    for len in (min_overlap..=max_overlap).rev() {
        if let Some(prefix) = secret_trimmed.get(..len)
            && body.ends_with(prefix)
        {
            return true;
        }
        if let Some(suffix) = secret_trimmed.get(secret_trimmed.len().saturating_sub(len)..)
            && body.starts_with(suffix)
        {
            return true;
        }
    }
    false
}

/// Parse the 1-based `(first_line, last_line)` from a listed hit's leading
/// `12:` or `12-14:` label, if present.
fn line_range_of_label(hit: &str) -> Option<(usize, usize)> {
    let prefix = line_label(hit);
    if prefix == 0 {
        return None;
    }
    let label = hit.get(..prefix - 1)?;
    match label.split_once('-') {
        Some((first, last)) => Some((first.parse().ok()?, last.parse().ok()?)),
        None => {
            let line = label.parse().ok()?;
            Some((line, line))
        }
    }
}

fn object_line_range(
    fields: &serde_json::Map<String, serde_json::Value>,
) -> Option<(usize, usize)> {
    let line = fields
        .get("line")
        .or_else(|| fields.get("startLine"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&v| v > 0)?;
    let end = fields
        .get("endLine")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .map_or(line, |end| end.max(line));
    Some((line, end))
}

fn mask_value_with_spans(
    judged: &JudgedText,
    values: &[(&str, &str)],
    value: &mut serde_json::Value,
    at: Shown<'_>,
    inherited_lines: Option<(usize, usize)>,
) -> bool {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            if CLOSED.contains(&at.key) {
                return false;
            }
            let lines = if at.listed {
                line_range_of_label(text).or(inherited_lines)
            } else {
                inherited_lines
            };
            let masked = match lines {
                Some((first, last)) => judged.mask_text_for_lines(text, first, last),
                None => scrubbed_by(values, text),
            };
            if let Some(shown) = masked {
                *text = shown;
                true
            } else {
                false
            }
        }
        Value::Array(items) => {
            let at = Shown { listed: true, ..at };
            items
                .iter_mut()
                .filter(|item| at.key != "files" || !item.is_string())
                .fold(false, |changed, item| {
                    mask_value_with_spans(judged, values, item, at, inherited_lines) | changed
                })
        }
        Value::Object(fields) => {
            if is_call(fields) {
                return false;
            }
            let lines = object_line_range(fields).or(inherited_lines);
            fields
                .iter_mut()
                .filter(|(key, _)| !PLACES.contains(&key.as_str()) && !key.ends_with('/'))
                .fold(false, |changed, (key, field)| {
                    let at = Shown { key, listed: false };
                    mask_value_with_spans(judged, values, field, at, lines) | changed
                })
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Where a row shows a text: the key it is under, and whether it is an entry
/// of a list there.
#[derive(Clone, Copy, Default)]
struct Shown<'a> {
    key: &'a str,
    listed: bool,
}

/// Whether an object of a row is a call an agent can run, not evidence.
pub fn is_call(fields: &serde_json::Map<String, serde_json::Value>) -> bool {
    fields.get("tool").is_some_and(serde_json::Value::is_string)
        && fields
            .get("input")
            .is_some_and(serde_json::Value::is_object)
}

/// Hands `change` every text `value` shows, except where it names a place or
/// a call ([`PLACES`]). Whether `change` changed any.
fn each_text(
    value: &mut serde_json::Value,
    at: Shown<'_>,
    change: &mut dyn FnMut(&mut String, Shown<'_>) -> bool,
) -> bool {
    use serde_json::Value;
    match value {
        Value::String(text) => change(text, at),
        Value::Array(items) => {
            let at = Shown { listed: true, ..at };
            items
                .iter_mut()
                // A bare string among `files` is a path.
                .filter(|item| at.key != "files" || !item.is_string())
                .fold(false, |changed, item| each_text(item, at, change) | changed)
        }
        Value::Object(fields) => {
            if is_call(fields) {
                return false;
            }
            fields
                .iter_mut()
                // A folder group's entries are file names.
                .filter(|(key, _)| !PLACES.contains(&key.as_str()) && !key.ends_with('/'))
                .fold(false, |changed, (key, field)| {
                    let at = Shown { key, listed: false };
                    each_text(field, at, change) | changed
                })
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Keys of a row that name a place or a call, never a source's text.
const PLACES: [&str; 8] = [
    "path",
    "root",
    "dir",
    "workspaceRoot",
    "repoPath",
    "next",
    "related",
    "resume",
];

/// Keys of a row whose value comes from a closed set or is a digest, never a
/// source's text: they stay when the row's text is withheld.
const CLOSED: [&str; 24] = [
    "kind",
    "role",
    "importRole",
    "level",
    "severity",
    "status",
    "source",
    "configuration",
    "importerScan",
    "importerScanRoot",
    "diagnostics",
    "command",
    "parser",
    "language",
    "inferredLanguage",
    "operation",
    "partialReasons",
    "reason",
    "sourceDigest",
    "digest",
    "sourceId",
    "sourceIds",
    "occurrenceId",
    "representationId",
];

/// Hides every text `row` shows, for a row about a source that could not be
/// judged: what a read of it hides is unknown, so all of it is. Its places
/// and calls ([`PLACES`]), its closed values ([`CLOSED`]), its numbers and
/// the line a listed hit starts with stay. Whether any text was hidden.
pub fn withhold_text(row: &mut serde_json::Value) -> bool {
    each_text(row, Shown::default(), &mut |text, at| {
        let kept = if at.listed { line_label(text) } else { 0 };
        if CLOSED.contains(&at.key) || text.len() == kept {
            return false;
        }
        *text = text.get(..kept).unwrap_or_default().to_owned() + REDACTED;
        true
    })
}

/// The length of the line (`12:`) or line range (`12-14:`) a listed hit
/// starts with; 0 when it starts with none.
fn line_label(hit: &str) -> usize {
    let number = |text: &str| {
        (1..=9).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
    };
    hit.split_once(':')
        .filter(|(label, _)| match label.split_once('-') {
            Some((first, last)) => number(first) && number(last),
            None => number(label),
        })
        .map_or(0, |(label, _)| label.len() + 1)
}

/// `text` with each of `values` (longest first) shown as its placeholder:
/// one of [`SCRUBBED_ANYWHERE`] characters or more wherever it occurs, a
/// shorter one only where it stands as a whole token; `None` when none
/// occurs.
fn scrubbed_by(values: &[(&str, &str)], text: &str) -> Option<String> {
    let mut out: Option<String> = None;
    for &(value, placeholder) in values {
        let current = out.as_deref().unwrap_or(text);
        if !current.contains(value) {
            continue;
        }
        let anywhere = value.chars().count() >= SCRUBBED_ANYWHERE;
        let mut next = String::with_capacity(current.len());
        let mut rest = current;
        let mut changed = false;
        while let Some(at) = rest.find(value) {
            let (before, found) = rest.split_at(at);
            let after = found.get(value.len()..).unwrap_or_default();
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let token = !before.chars().next_back().is_some_and(word)
                && !after.chars().next().is_some_and(word);
            next.push_str(before);
            if anywhere || token {
                next.push_str(placeholder);
                changed = true;
            } else {
                next.push_str(value);
            }
            rest = after;
        }
        next.push_str(rest);
        if changed {
            out = Some(next);
        }
    }
    out
}

/// What a text search matches of a file whose bytes are `bytes`, with the
/// ranges of it the pass wrote ([`octocode_engine::types::ServedText`]):
/// `None` when `judge` replaced nothing of its text (it returns `None`), so
/// the bytes are searched as they are. `judge` judges the source's text whole, as a read of it is, and
/// is given that text as a row's whole-source check reads it (each line
/// decoded alone, its line break dropped, the lines joined by `\n`), so one
/// kept pass of that text serves both. Where that text is the source's own
/// bytes (UTF-8, `\n` breaks), `judge` is given them, not a copy. Otherwise every line the pass
/// replaced any byte of is the line as a read serves it, and every other
/// line keeps its own bytes and terminator, so a hit's line, and its column
/// on a line the pass left whole, are the file's. A hit is then never made by
/// bytes a read withholds, nor by what is around them (a lookaround, a word
/// boundary). Each byte the pass wrote on a served line (a placeholder, a
/// blank a replaced line break folds to) is in `written`: a match the search
/// counts takes none of them, or holds whatever was written there
/// ([`octocode_engine::types::ServedText`]), so a search for a placeholder
/// finds only the source's own spelling of it. A search reads a file up to
/// its first NUL: only that text is judged, and the bytes from it on follow
/// unchanged.
pub fn searched_text(
    bytes: &[u8],
    judge: impl FnOnce(&str) -> Option<JudgedText>,
) -> Option<octocode_engine::types::ServedText> {
    let end = memchr::memchr(0, bytes).unwrap_or(bytes.len());
    let (head, tail) = bytes.split_at(end);
    // Fast path for ordinary LF-delimited UTF-8 files (99.9% of source files):
    // judge the borrowed slice directly without allocating per-line vectors
    // unless the pass actually redacted something.
    let decoded = octocode_engine::text::has_utf16_bom(head)
        .then(|| octocode_engine::text::decode(head).text.into_owned());
    let (own, lines, judged) = if decoded.is_none()
        && memchr::memchr2(b'\r', 0, head).is_none()
        && let Ok(raw) = std::str::from_utf8(head)
    {
        let joined = raw.strip_suffix('\n').unwrap_or(raw);
        let judged = judge(joined)?;
        if !judged.is_redacted() {
            return None;
        }
        let own: Vec<&[u8]> = head.split_inclusive(|byte| *byte == b'\n').collect();
        let lines: Vec<std::borrow::Cow<'_, str>> = own
            .iter()
            .map(|line| {
                // SAFETY: `head` was validated UTF-8 above and split on ASCII `\n`.
                let text = unsafe { std::str::from_utf8_unchecked(line) };
                std::borrow::Cow::Borrowed(text.strip_suffix('\n').unwrap_or(text))
            })
            .collect();
        (own, lines, judged)
    } else {
        // Each source line's own bytes, and its text: a UTF-16 source's lines are
        // its decoded text's.
        let own: Vec<&[u8]> = match &decoded {
            Some(text) => text
                .as_bytes()
                .split_inclusive(|byte| *byte == b'\n')
                .collect(),
            None => head.split_inclusive(|byte| *byte == b'\n').collect(),
        };
        let lines: Vec<std::borrow::Cow<'_, str>> = own
            .iter()
            .map(
                |line| match octocode_engine::text::Decoded::interior(line).text {
                    std::borrow::Cow::Borrowed(text) => {
                        std::borrow::Cow::Borrowed(text.trim_end_matches(['\n', '\r']))
                    }
                    std::borrow::Cow::Owned(text) => {
                        std::borrow::Cow::Owned(text.trim_end_matches(['\n', '\r']).to_owned())
                    }
                },
            )
            .collect();
        let source = decoded.as_ref().map_or(head, |text| text.as_bytes());
        let judged = judge(&joined_lines(source, &lines))?;
        if !judged.is_redacted() {
            return None;
        }
        (own, lines, judged)
    };
    let mut out = Vec::with_capacity(head.len() + tail.len());
    let mut written: Vec<std::ops::Range<usize>> = Vec::new();
    let mut at = 0;
    for (index, (line, own_line)) in lines.iter().zip(&own).enumerate() {
        // A line and the break after it: a pass that replaced only the break
        // changed the line too.
        let range = at..(at + line.len() + 1).min(judged.raw().len());
        at += line.len() + 1;
        if !judged.exposes(&range) {
            out.extend_from_slice(own_line);
            continue;
        }
        let served = judged.lines(index + 1, 1);
        let start = out.len();
        // What the pass wrote on the line, at its place in the searched text;
        // a line no read serves is the placeholder, written whole.
        match &served {
            Some(_) => written.extend(
                judged
                    .written_in_line(index + 1)
                    .into_iter()
                    .map(|range| start + range.start..start + range.end),
            ),
            None => written.push(start..start + REDACTED.len()),
        }
        let served = served.as_deref().unwrap_or(REDACTED);
        // One line stays one line.
        out.extend(
            served
                .bytes()
                .map(|byte| if byte == b'\n' { b' ' } else { byte }),
        );
        let terminator = if own_line.ends_with(b"\r\n") {
            &b"\r\n"[..]
        } else if own_line.ends_with(b"\n") {
            &b"\n"[..]
        } else {
            &[]
        };
        out.extend_from_slice(terminator);
    }
    out.extend_from_slice(tail);
    Some(octocode_engine::types::ServedText { text: out, written })
}

/// `lines`, each cut from its own line of `source` (split after each `\n`)
/// with its end trimmed, joined by `\n`: borrowed from `source` when that is
/// the same text, every line its own bytes with only its `\n` dropped;
/// otherwise (a decoded line, a dropped `\r`) a copy.
fn joined_lines<'a>(
    source: &'a [u8],
    lines: &[std::borrow::Cow<'a, str>],
) -> std::borrow::Cow<'a, str> {
    // Each line starts where its source line does, the byte after the one
    // before it and that line's `\n`: then nothing but that `\n` was dropped.
    let mut end = 0;
    for (index, line) in lines.iter().enumerate() {
        let start = if index == 0 { 0 } else { end + 1 };
        match line {
            std::borrow::Cow::Borrowed(line)
                if source
                    .get(start..)
                    .is_some_and(|rest| rest.as_ptr() == line.as_ptr()) =>
            {
                end = start + line.len();
            }
            _ => return lines.join("\n").into(),
        }
    }
    match source.get(..end).map(std::str::from_utf8) {
        Some(Ok(text)) => text.into(),
        _ => lines.join("\n").into(),
    }
}

/// Whether a match of `literal` (compared ignoring case when `fold`) could
/// take text [`searched_text`] writes or moves rather than the source's own
/// bytes at their place: a placeholder or a part of one (a later pass may
/// replace part of an earlier one's), a line break a replaced value keeps
/// and the blanks or diff markers that follow it there, a character a lossy
/// decoding of a changed line writes, or a line break a served line folds to
/// a blank. Any other match is the source's own bytes, so a source without
/// it serves a text without it.
pub fn meets_written(literal: &str, fold: bool) -> bool {
    static WRITTEN: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let mut written = octocode_security::pattern_placeholders().to_vec();
        written.push(crate::security::key_fragment_placeholder());
        written.push(octocode_security::SANITIZER_FAILURE_PLACEHOLDER.to_owned());
        written.push(REDACTED.to_owned());
        written
    });
    literal.contains(['[', ']', '\n', '\r', char::REPLACEMENT_CHARACTER])
        || literal.starts_with([' ', '\t', '+', '-'])
        || WRITTEN.iter().any(|written| holds(written, literal, fold))
}

/// Whether `text` holds `part`, each character compared ignoring case when
/// `fold` (as a search's simple case folding: `K` holds the Kelvin sign).
fn holds(text: &str, part: &str, fold: bool) -> bool {
    let same = |a: char, b: char| {
        a == b
            || (fold
                && (a.to_lowercase().eq(b.to_lowercase()) || a.to_uppercase().eq(b.to_uppercase())))
    };
    let text = text.chars().collect::<Vec<_>>();
    let part = part.chars().collect::<Vec<_>>();
    part.is_empty()
        || part.len() <= text.len()
            && text
                .windows(part.len())
                .any(|window| window.iter().zip(&part).all(|(a, b)| same(*a, *b)))
}

/// A kept judgment: the digest of the text judged, and the judgment.
type KeptSource = ([u8; 32], Arc<JudgedText>);

/// What one request judged whole and showed: the sources its rows cut their
/// text from, each judged once, and the texts it showed of them. A source is
/// kept under its path and the digest of the text judged, so a file that
/// changed between two rows is judged again.
#[derive(Default)]
pub struct JudgedFiles {
    files: Mutex<HashMap<PathBuf, KeptSource>>,
    /// Paths judged whole without being kept ([`Self::judged_whole`]).
    whole: Mutex<std::collections::HashSet<PathBuf>>,
    shown: Mutex<HashMap<[u8; 32], String>>,
}

impl JudgedFiles {
    /// `raw`, the decoded text of the file at `path`, judged whole: the
    /// judgment this request already made of the same text, else the one
    /// `judge` makes of it (given the text's digest), kept for the request's
    /// other rows of that file.
    pub fn judge(
        &self,
        raw: &str,
        path: &Path,
        judge: impl FnOnce(&[u8; 32]) -> JudgedText,
    ) -> Arc<JudgedText> {
        let digest = sha256_digest(raw.as_bytes());
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, judged)) = files.get(path)
            && *known == digest
        {
            return Arc::clone(judged);
        }
        let judged = Arc::new(judge(&digest));
        files.insert(path.to_path_buf(), (digest, Arc::clone(&judged)));
        judged
    }

    /// Notes that this request judged the file at `path` whole and cut its
    /// rows from that judgment, without keeping the source: a tool that
    /// settles all of a file's rows in one pass holds nothing of it after.
    pub fn judged_whole(&self, path: &Path) {
        self.whole
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf());
    }

    /// Whether this request judged the file at `path` whole.
    pub fn is_judged(&self, path: &Path) -> bool {
        let whole = self.whole.lock().unwrap_or_else(PoisonError::into_inner);
        whole.contains(path)
            || self
                .files
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains_key(path)
    }

    /// Records `text` as a leaf this request shows of the source judged at
    /// `path`: built only from [`JudgedText::cut`]s and [`JudgedText::lines`]
    /// of it and what the runtime writes around them (line numbers, clip
    /// markers, joins). The output gate judges such a leaf as a piece of its
    /// judged source.
    pub fn show(&self, path: &Path, text: &str) {
        if text.is_empty() {
            return;
        }
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                sha256_digest(text.as_bytes()),
                path.to_string_lossy().into_owned(),
            );
    }

    /// The texts this request showed, for the output gate.
    pub fn leaves(&self) -> super::JudgedLeaves {
        let shown = std::mem::take(&mut *self.shown.lock().unwrap_or_else(PoisonError::into_inner));
        super::JudgedLeaves::shown(shown)
    }
}

impl std::fmt::Debug for JudgedFiles {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JudgedFiles")
            .finish_non_exhaustive()
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Source bytes this thread judged whole, for the tests that count scans
    /// (this crate's and, with `test-support`, the tools').
    pub(crate) static JUDGED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Source bytes the whole-source pass scanned on this thread so far.
#[cfg(any(test, feature = "test-support"))]
pub fn scanned_on_this_thread() -> usize {
    JUDGED_BYTES.with(std::cell::Cell::get)
}

/// Accumulate `bytes` scanned on a worker thread back into the caller thread's counter.
#[cfg(any(test, feature = "test-support"))]
pub fn add_scanned_on_this_thread(bytes: usize) {
    JUDGED_BYTES.with(|cell| cell.set(cell.get().saturating_add(bytes)));
}

#[cfg(test)]
mod tests;
