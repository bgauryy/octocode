//! JSON walker that redacts every domain string leaf — including `location`
//! values and the `query`/`why` leaves of executable `next` continuations —
//! while preserving object structure.
//!
//! Every leaf is handed to the sanitizer with the `path` of the nearest
//! enclosing object that names one (a returned file's content, a search
//! match's line): the path says what language the text is in, and nothing
//! else about the net is relaxed.
//!
//! Redaction is a no-op unless a real secret matches, so scanning continuation
//! and location leaves is safe: only known secret patterns match. Tool names
//! pass the same check; no content can bypass it by using a field named `tool`.
//! Continuation state is scanned too: shape alone cannot establish who wrote
//! it, and an opaque runtime handle contains no known credential pattern.
//!
//! A secret is often recognisable only by its context (`awsSecret = "…"`),
//! while another leaf about the same source repeats the bare value (an
//! structureSearch capture, a hover fragment). Every value the sanitizer redacted
//! is therefore redacted again where a leaf about that source repeats it;
//! the leaf it was judged in keeps what its own rules decided, and a leaf of
//! another source is judged by its own rules alone.
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Shortest redacted value propagated to other leaves; shorter values are too
/// generic to identify as the same secret.
const MIN_PROPAGATED_SECRET_CHARS: usize = 8;

/// What a sanitizer returns for one string: its sanitized text (`String`),
/// or that text only when it differs (`Option`, `None`: unchanged).
pub trait Rewrite {
    /// The new text; `None` when it equals `original`.
    fn change(self, original: &str) -> Option<String>;
}

impl Rewrite for String {
    fn change(self, original: &str) -> Option<String> {
        (self != original).then_some(self)
    }
}

impl Rewrite for Option<String> {
    fn change(self, original: &str) -> Option<String> {
        self.filter(|text| text != original)
    }
}

/// Each object key's change within one walk, by key text. A sanitizer is a
/// pure function of its text and path, and a key is scanned without a path,
/// so a key every row repeats (`line`, `value`, `path`) is scanned once.
/// Keys are short and looked up once per object entry: a fast hash.
type KeyChanges = HashMap<String, Option<String>, foldhash::fast::RandomState>;

/// A sanitizer failed on a leaf: the walk stops there, and the caller that
/// adapted the sanitizer returns the error it kept.
struct Refused;

/// What the walk hands each leaf to, with its path and the path a marked
/// leaf's source was judged at: its new text, `None` when unchanged. One type
/// for every sanitizer, so the walk is compiled once.
type Sanitize<'a> =
    dyn FnMut(&str, Option<&str>, Option<&str>) -> Result<Option<String>, Refused> + 'a;

/// What one walk of a value found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Walked {
    /// Whether the walk changed any text or key.
    pub(crate) changed: bool,
    /// For an envelope judged with [`Messages::Authored`]: the placeholders
    /// each row's `data` held before the walk, its messages aside, in row
    /// order ([`crate::response::rows::placeholders_per_row`]).
    pub(crate) placeholders: Vec<usize>,
}

/// `sanitize` gets each string leaf and the file path of its enclosing result,
/// if any, and must be a pure function of the two: an object key repeated in
/// the value is handed to it once. Returns whether any data changed.
pub fn sanitize_json<E, R: Rewrite>(
    value: &mut Value,
    sanitize: &mut impl FnMut(&str, Option<&str>) -> Result<R, E>,
) -> Result<bool, E> {
    sanitize_judged_json(
        value,
        &super::JudgedLeaves::default(),
        &super::Admitted::default(),
        Messages::Judged,
        &mut |text, path, _| sanitize(text, path),
    )
    .map(|walked| walked.changed)
}

/// How a walk treats the runtime's own messages of a response envelope
/// ([`crate::contracts::envelope::message_paths`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Messages {
    /// Judged like every other leaf.
    Judged,
    /// Never judged as text of the row's file: out of the structured pass,
    /// judged by the pathless net alone, and a value the walk hid in another
    /// leaf is hidden where a message repeats it. Tool handlers compose
    /// messages; this response boundary screens their quoted outside text
    /// without applying an unrelated source file's assignment rules.
    Authored,
}

/// Leaves taken out of a value while it is judged, each with its JSON
/// pointer; `null` stands in their place until they are put back.
pub(super) struct Held(Vec<(String, Value)>);

impl Held {
    fn take(value: &mut Value, paths: Vec<Vec<String>>) -> Self {
        Self(
            paths
                .iter()
                .map(|path| crate::json_pointer::of(path))
                .filter_map(|pointer| {
                    let leaf = std::mem::take(value.pointer_mut(&pointer)?);
                    Some((pointer, leaf))
                })
                .collect(),
        )
    }

    /// Each leaf back at its pointer. Judging replaces strings and renames
    /// only keys that hold a secret, never the runtime's own keys a pointer
    /// names; a value the gate replaced whole (a scan failure) takes none.
    pub(super) fn restore(self, value: &mut Value) {
        for (pointer, leaf) in self.0 {
            if let Some(slot) = value.pointer_mut(&pointer).filter(|slot| slot.is_null()) {
                *slot = leaf;
            }
        }
    }
}

/// [`sanitize_json`] where `sanitize` also gets, for a leaf `judged` marks
/// (and whose text still has the marked digest), the path its whole source
/// was judged at. A mark is resolved as the walk reaches its leaf. A value
/// redacted in one leaf is redacted where a leaf about the same source
/// repeats it ([`Hidden`]), except inside a string of `own`, the request's
/// admitted text, that a leaf repeats ([`super::Admitted::replace_outside`]).
///
/// With [`Messages::Authored`], envelope messages are scanned without a file
/// context. All continuation strings and keys still pass the same detector.
pub(crate) fn sanitize_judged_json<E, R: Rewrite>(
    value: &mut Value,
    judged: &super::JudgedLeaves,
    own: &super::Admitted,
    messages: Messages,
    sanitize: &mut impl FnMut(&str, Option<&str>, Option<&str>) -> Result<R, E>,
) -> Result<Walked, E> {
    let mut error = None;
    let walked = judge_json(value, judged, own, messages, &mut |text, path, source| {
        sanitize(text, path, source)
            .map(|rewrite| rewrite.change(text))
            .map_err(|failed| {
                error = Some(failed);
                Refused
            })
    });
    match error {
        Some(error) => Err(error),
        // Only the sanitizer refuses, and its error is kept above.
        None => Ok(walked.unwrap_or_default()),
    }
}

fn judge_json(
    value: &mut Value,
    judged: &super::JudgedLeaves,
    own: &super::Admitted,
    messages: Messages,
    sanitize: &mut Sanitize<'_>,
) -> Result<Walked, Refused> {
    let mut authored = match messages {
        Messages::Authored => Held::take(value, crate::contracts::envelope::message_paths(value)),
        Messages::Judged => Held(Vec::new()),
    };
    let mut redacted: Vec<Hidden> = Vec::new();
    let mut changed = false;
    let mut placeholders = Vec::new();
    let marks = judged.marks(value);
    let mut hide = |text: &str, path: Option<&str>, source: Option<&str>| {
        let clean = sanitize(text, path, source)?;
        if let Some(clean) = &clean {
            changed = true;
            Hidden::of_leaf(text, clean, path, &mut redacted);
        }
        Ok(clean)
    };
    let mut walker = Walker::new(marks, &mut hide);
    let judging = match messages {
        Messages::Authored => walker.envelope(value, &mut placeholders),
        Messages::Judged => walker.walk(value, None),
    };
    let judging = judging.and_then(|()| {
        for (_, message) in &mut authored.0 {
            let Value::String(text) = message else {
                continue;
            };
            if let Some(clean) = sanitize(text, None, None)? {
                changed = true;
                Hidden::of_leaf(text, &clean, None, &mut redacted);
                *text = clean;
            }
        }
        Ok(())
    });
    authored.restore(value);
    judging?;
    if redacted.is_empty() {
        return Ok(Walked {
            changed,
            placeholders,
        });
    }
    // Longest first, so a value never leaves the tail of a longer one behind.
    redacted.sort_by(|a, b| {
        b.secret
            .len()
            .cmp(&a.secret.len())
            .then_with(|| a.secret.cmp(&b.secret))
            .then_with(|| a.source.cmp(&b.source))
    });
    redacted.dedup_by(|a, b| a.secret == b.secret && a.source == b.source && a.origin == b.origin);
    // Preserve longest-first order within each source, and never compare a
    // leaf against secrets of unrelated files.
    let mut by_source: HashMap<Option<&str>, Vec<&Hidden>> = HashMap::new();
    for hidden in &redacted {
        by_source
            .entry(hidden.source.as_deref())
            .or_default()
            .push(hidden);
    }
    let mut spread = |text: &str, path: Option<&str>, _: Option<&str>| {
        let Some(secrets) = by_source.get(&path) else {
            return Ok(None);
        };
        let mut changed: Option<String> = None;
        let digest = std::cell::OnceCell::new();
        for hidden in secrets {
            if !hidden.reaches(text, &digest) {
                continue;
            }
            let current = changed.as_deref().unwrap_or(text);
            if let Some(replaced) =
                own.replace_outside(current, &hidden.secret, &hidden.placeholder)
            {
                changed = Some(replaced);
            }
        }
        Ok(changed)
    };
    Walker::new(super::judged::Marks::default(), &mut spread).walk(value, None)?;
    Ok(Walked {
        changed,
        placeholders,
    })
}

/// A value the walk hid, and where else it is hidden: in the leaves about the
/// same source (`source`: the path the leaf was judged with, `None` for no
/// known file; a fragment of that file such as a capture or a hover), except
/// the leaf it was judged in (`origin`, the digest of its judged text), whose
/// own rules already said which of its occurrences are secret.
struct Hidden {
    secret: String,
    placeholder: String,
    source: Option<String>,
    origin: [u8; 32],
}

impl Hidden {
    fn of_leaf(original: &str, clean: &str, path: Option<&str>, out: &mut Vec<Self>) {
        let mut values = Vec::new();
        redacted_values(original, clean, &mut values);
        let origin = octocode_engine::digest::sha256_digest(clean.as_bytes());
        out.extend(values.into_iter().map(|(secret, placeholder)| Self {
            secret,
            placeholder,
            source: path.map(str::to_owned),
            origin,
        }));
    }

    /// Whether this value is hidden in the leaf `text`, about `path`.
    fn reaches(&self, text: &str, digest: &std::cell::OnceCell<[u8; 32]>) -> bool {
        *digest.get_or_init(|| octocode_engine::digest::sha256_digest(text.as_bytes()))
            != self.origin
    }
}

/// The original values behind each placeholder of `clean`, paired with that
/// placeholder. Redaction keeps line count, so lines align one to one; a line
/// the redaction emptied (a multi-line secret's body) is wholly secret.
pub(super) fn redacted_values(original: &str, clean: &str, out: &mut Vec<(String, String)>) {
    let original_lines: Vec<&str> = original.split('\n').collect();
    let clean_lines: Vec<&str> = clean.split('\n').collect();
    if original_lines.len() != clean_lines.len() {
        return;
    }
    let mut last_placeholder: Option<&str> = None;
    for (before, after) in original_lines.into_iter().zip(clean_lines) {
        if before == after {
            continue;
        }
        if after.trim().is_empty() {
            if let Some(placeholder) = last_placeholder {
                push_value(before.trim(), placeholder, out);
            }
            continue;
        }
        let placeholders: Vec<_> = octocode_security::placeholder_regex()
            .find_iter(after)
            .collect();
        let Some(last) = placeholders.last() else {
            continue;
        };
        last_placeholder = Some(last.as_str());
        let Some(prefix) = after.get(..placeholders[0].start()) else {
            continue;
        };
        let Some(rest) = before.strip_prefix(prefix) else {
            continue;
        };
        let Some(tail) = after.get(last.end()..) else {
            continue;
        };
        let Some(mut rest) = rest.strip_suffix(tail) else {
            continue;
        };
        // Between two placeholders the kept text separates their values; an
        // empty separator leaves the two values joined under the first.
        for (index, placeholder) in placeholders.iter().enumerate() {
            let separator = placeholders
                .get(index + 1)
                .and_then(|next| after.get(placeholder.end()..next.start()))
                .filter(|separator| !separator.is_empty());
            match separator.and_then(|separator| rest.find(separator).map(|at| (at, separator))) {
                Some((at, separator)) => {
                    if let Some(head) = rest.get(..at) {
                        push_value(head, placeholder.as_str(), out);
                    }
                    rest = rest.get(at + separator.len()..).unwrap_or_default();
                }
                None => {
                    push_value(rest, placeholder.as_str(), out);
                    break;
                }
            }
        }
    }
}

fn push_value(value: &str, placeholder: &str, out: &mut Vec<(String, String)>) {
    if value.chars().count() >= MIN_PROPAGATED_SECRET_CHARS
        && value.chars().any(char::is_alphanumeric)
        && !octocode_security::placeholder_regex().is_match(value)
    {
        out.push((value.to_owned(), placeholder.to_owned()));
    }
}

/// One walk of a value: every string leaf and key through `sanitize`.
struct Walker<'w, 's> {
    keys: KeyChanges,
    marks: super::judged::Marks<'s>,
    /// The placeholders met so far in the row data being walked, as they
    /// were before the walk; `None` outside one.
    counted: Option<usize>,
    sanitize: &'w mut Sanitize<'w>,
}

impl<'w, 's> Walker<'w, 's> {
    fn new(marks: super::judged::Marks<'s>, sanitize: &'w mut Sanitize<'w>) -> Self {
        Self {
            keys: KeyChanges::default(),
            marks,
            counted: None,
            sanitize,
        }
    }

    /// [`Self::walk`] of a response envelope, which also adds to
    /// `placeholders` how many each row's `data` holds.
    fn envelope(
        &mut self,
        value: &mut Value,
        placeholders: &mut Vec<usize>,
    ) -> Result<(), Refused> {
        if rows_of(value, "results").is_none() {
            return self.walk(value, None);
        }
        let outside = self.marks.enter(value);
        let Some(map) = rows_of(value, "results") else {
            return Ok(());
        };
        self.sanitize_keys(map)?;
        for (key, child) in map.iter_mut() {
            let around = self.marks.enter(child);
            match child {
                Value::Array(rows) if key == "results" => {
                    for row in rows {
                        placeholders.push(self.row(row)?);
                    }
                }
                child => self.walk(child, None)?,
            }
            self.marks.leave(around);
        }
        self.marks.leave(outside);
        Ok(())
    }

    /// [`Self::walk`] of an envelope's row; the placeholders its `data` held.
    fn row(&mut self, row: &mut Value) -> Result<usize, Refused> {
        let outside = self.marks.enter(row);
        let Some(fields) = rows_of(row, "data") else {
            self.walk(row, None)?;
            self.marks.leave(outside);
            return Ok(0);
        };
        self.sanitize_keys(fields)?;
        let mut held = 0;
        for (key, child) in fields.iter_mut() {
            if key == "data" {
                self.counted = Some(0);
                self.walk(child, None)?;
                held = self.counted.take().unwrap_or_default();
            } else {
                self.walk(child, None)?;
            }
        }
        self.marks.leave(outside);
        Ok(held)
    }

    fn count(&mut self, text: &str) {
        if let Some(counted) = &mut self.counted {
            *counted += super::placeholders(text);
        }
    }

    fn leaf(&mut self, text: &str, path: Option<&str>) -> Result<Option<String>, Refused> {
        self.count(text);
        let source = self.marks.of(text);
        (self.sanitize)(text, path, source)
    }

    fn walk(&mut self, value: &mut Value, path: Option<&str>) -> Result<(), Refused> {
        let outside = self.marks.enter(value);
        match value {
            Value::String(text) => {
                if let Some(clean) = self.leaf(text, path)? {
                    *text = clean;
                }
            }
            Value::Array(values) => {
                for child in values {
                    self.walk(child, path)?;
                }
            }
            Value::Object(map) => self.object(map, path)?,
            _ => {}
        }
        self.marks.leave(outside);
        Ok(())
    }

    fn object(&mut self, map: &mut Map<String, Value>, path: Option<&str>) -> Result<(), Refused> {
        self.sanitize_keys(map)?;
        // An object's own `path` names the source of its leaves, read
        // before any redaction rewrites it. Its buffer is taken out of its
        // slot (the same bytes, no copy), so the leaves beside it borrow it
        // while the walk rewrites them, and is put back afterwards.
        let Some(Value::String(slot)) = map.get_mut("path") else {
            for child in map.values_mut() {
                self.walk(child, path)?;
            }
            return Ok(());
        };
        let own = std::mem::take(slot);
        let mut own_clean = None;
        let walked = self.beside(map, &own, &mut own_clean);
        if let Some(Value::String(slot)) = map.get_mut("path") {
            *slot = own_clean.unwrap_or(own);
        }
        walked
    }

    /// [`Self::walk`] of the entries of an object whose own `path` value,
    /// `own`, is out of its slot: that entry's sanitized text goes to
    /// `own_clean` (unchanged: `None`), every other entry is walked with
    /// `own` as its path.
    fn beside(
        &mut self,
        map: &mut Map<String, Value>,
        own: &str,
        own_clean: &mut Option<String>,
    ) -> Result<(), Refused> {
        for (key, child) in map.iter_mut() {
            if key == "path" {
                *own_clean = self.leaf(own, Some(own))?;
            } else {
                self.walk(child, Some(own))?;
            }
        }
        Ok(())
    }

    /// Redact secrets in object keys (content-derived keys such as paths or
    /// ids can carry one). The map is rebuilt in order only when a key
    /// changes; a redacted key that collides with another gets a ` #n` suffix
    /// so no entry is dropped.
    fn sanitize_keys(&mut self, map: &mut Map<String, Value>) -> Result<(), Refused> {
        let mut renamed = Vec::new();
        for (index, key) in map.keys().enumerate() {
            self.count(key);
            let change = match self.keys.get(key) {
                Some(change) => change.clone(),
                None => {
                    // A key is a name, never a file's text: no path context.
                    let change = (self.sanitize)(key, None, None)?;
                    self.keys.insert(key.clone(), change.clone());
                    change
                }
            };
            if let Some(clean) = change {
                renamed.push((index, clean));
            }
        }
        if renamed.is_empty() {
            return Ok(());
        }
        let mut renamed = renamed.into_iter().peekable();
        let entries = std::mem::take(map);
        for (index, (key, value)) in entries.into_iter().enumerate() {
            let key = match renamed.next_if(|(at, _)| *at == index) {
                Some((_, clean)) => clean,
                None => key,
            };
            let mut unique = key.clone();
            let mut n = 2;
            while map.contains_key(&unique) {
                unique = format!("{key} #{n}");
                n += 1;
            }
            map.insert(unique, value);
        }
        Ok(())
    }
}

/// The entries of `value`, an object of a response envelope that holds `key`
/// and names no `path` of its own (whose leaves would be read against it).
fn rows_of<'v>(value: &'v mut Value, key: &str) -> Option<&'v mut Map<String, Value>> {
    value
        .as_object_mut()
        .filter(|map| map.contains_key(key) && !map.contains_key("path"))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod placeholder_coverage_tests;
