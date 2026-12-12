//! Leaves a tool judged against their whole source.
//!
//! The output gate judges each string leaf alone ([`super::ContentSecurity::sanitize_leaf`]).
//! A leaf cut from a source that the whole-source pass already judged
//! (`ContentScan::redact_source_lines`) is judged there with the syntax
//! around it; alone, a fragment that fails to parse reads as data. Such a
//! leaf is marked: a JSON pointer and the digest of its text, held beside the
//! result value and never inside it, so no input, key or serialized field
//! can set one. The gate honors a mark only where the leaf at that pointer
//! still has that digest; a leaf changed after it was judged (a page cut, a
//! hint, a transformed view) is judged by the full gate again. An unchanged
//! marked leaf keeps the whole-source judgment without rescanning its cuts.
//!
//! A tool that shows many fragments of the sources it judged
//! ([`JudgedText`]) marks them by text instead: the digests of the texts it
//! showed, held beside its row and scoped to that row's data
//! ([`JudgedLeaves::shown`]). A leaf there with one of those digests is that
//! judged text, wherever the row puts it.
//!
//! A tool that serves source as written (structureSearch code shape,
//! lspSearch) marks its row's data instead ([`JudgedLeaves::as_written`]):
//! the gate of an agent's reply passes the source text the row shows
//! unjudged ([`written_leaves`]), and judges every path, call and note in
//! it as any row's. Its text never reaches a provider unjudged: an egress
//! shows what the whole-source judgment of each file it was cut from hides
//! as that judgment's placeholder, then drops the mark, so the full gate
//! judges the rest ([`JudgedLeaves::for_egress`]).
use octocode_engine::digest::sha256_digest;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// Text the whole-source pass returned for the file at `path`: the only
/// source of [`JudgedLeaf`]s.
pub struct JudgedSource<'a> {
    text: &'a str,
    path: &'a Path,
}

impl<'a> JudgedSource<'a> {
    /// `text` as `redact_source_lines` (or the large-source sealing built on
    /// it) returned it for the file at `path`, the path it scanned with, or
    /// that text with only the whitespace and comments between its tokens
    /// dropped and its lines numbered (a compact view): the tokens such a
    /// layout shows are the judged ones, in their order.
    pub fn new(text: &'a str, path: &'a Path) -> Self {
        Self { text, path }
    }

    /// `leaf` judged with this source: `None` unless it is a non-empty piece
    /// of the judged text, or such pieces with lines of the runtime's own
    /// between them, the ones `seam` names (the marker a read writes between
    /// two windows of a file). Every run of lines between two seams must be
    /// a piece of the judged text, so a transformed view never passes as
    /// judged, and a read of several ranges is judged as the whole read of
    /// the same lines is.
    pub fn leaf(&self, leaf: &str, seam: impl Fn(&str) -> bool) -> Option<JudgedLeaf> {
        let held = |piece: &str| {
            piece.is_empty()
                || memchr::memmem::find(self.text.as_bytes(), piece.as_bytes()).is_some()
        };
        // The run of lines since the last seam, and whether any line is no seam.
        let (mut run, mut any) = (0..0, false);
        for record in leaf.split_inclusive('\n') {
            let end = run.end + record.len();
            if seam(record) {
                if !held(leaf.get(run.clone())?) {
                    return None;
                }
                run = end..end;
            } else {
                (run.end, any) = (end, true);
            }
        }
        (any && held(leaf.get(run)?)).then(|| JudgedLeaf {
            digest: digest(leaf),
            source: self.path.to_string_lossy().into_owned(),
        })
    }
}

/// The digest of a judged leaf's text and the path its source was judged at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JudgedLeaf {
    digest: [u8; 32],
    source: String,
}

/// The marked leaves of one value: by JSON pointer, by text under a
/// pointer (each set of shown texts with the pointer of the data it marks),
/// and the values served as written, by pointer.
/// Boxed when non-empty so unjudged rows carry one pointer (`8` B) on stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JudgedLeaves(Option<Box<JudgedLeavesInner>>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct JudgedLeavesInner {
    pointed: Vec<(String, JudgedLeaf)>,
    shown: Vec<(String, Shown)>,
    /// Values whose keys and leaves the tool serves as written
    /// ([`JudgedLeaves::as_written`]).
    written: Vec<String>,
}

const _: () = assert!(std::mem::size_of::<JudgedLeaves>() == std::mem::size_of::<usize>());

/// Texts a row showed of its judged sources, by digest, with the path each
/// source was judged at.
type Shown = std::sync::Arc<HashMap<[u8; 32], String>>;

impl JudgedLeaves {
    fn inner_mut(&mut self) -> &mut JudgedLeavesInner {
        self.0.get_or_insert_with(Box::default)
    }

    /// Marks every string leaf of the value whose text is one `shown` holds
    /// ([`JudgedFiles::leaves`]).
    pub fn shown(shown: HashMap<[u8; 32], String>) -> Self {
        if shown.is_empty() {
            return Self::default();
        }
        Self(Some(Box::new(JudgedLeavesInner {
            pointed: Vec::new(),
            shown: vec![(String::new(), std::sync::Arc::new(shown))],
            written: Vec::new(),
        })))
    }

    /// Marks the value as a row that serves its source as written: the
    /// output gate of an agent's reply passes the source text it shows
    /// unjudged (`written_leaves`) and keeps the reply in this process
    /// ([`super::Sanitized::held`]). The row's keys, paths, calls and notes,
    /// and every other part of the reply (errors, other rows, the envelope),
    /// are judged as before.
    pub fn as_written() -> Self {
        Self(Some(Box::new(JudgedLeavesInner {
            written: vec![String::new()],
            ..JudgedLeavesInner::default()
        })))
    }

    /// These marks for `value` when it leaves this machine (a provider's
    /// request). A value served as written first shows every value the
    /// whole-source judgment of each of `sources` (the files its rows were
    /// cut from) hides as that judgment's placeholder
    /// ([`JudgedText::scrubbed`]), as a read of those files shows them; the
    /// full gate then judges it, so only whole-source judgments stay.
    #[must_use]
    pub fn for_egress(self, value: &mut Value, sources: &[JudgedText]) -> Self {
        let Some(mut inner) = self.0 else {
            return Self::default();
        };
        for pointer in std::mem::take(&mut inner.written) {
            if let Some(written) = value.pointer_mut(&pointer) {
                for source in sources {
                    source.scrub(written);
                }
            }
        }
        Self(Some(inner))
    }

    /// Whether any value is marked as served as written
    /// ([`Self::as_written`]).
    #[must_use]
    pub fn is_written(&self) -> bool {
        !self.written().is_empty()
    }

    /// The pointers of the values marked as served as written.
    pub(super) fn written(&self) -> &[String] {
        self.0
            .as_ref()
            .map_or(&[], |inner| inner.written.as_slice())
    }

    /// Marks the string leaf at `pointer` (RFC 6901) as `leaf`.
    pub fn mark(&mut self, pointer: impl Into<String>, leaf: JudgedLeaf) {
        self.inner_mut().pointed.push((pointer.into(), leaf));
    }

    /// These marks for the value placed at `prefix` of an enclosing value.
    pub fn under(self, prefix: &str) -> Self {
        let Some(inner) = self.0 else {
            return Self::default();
        };
        Self(Some(Box::new(JudgedLeavesInner {
            pointed: inner
                .pointed
                .into_iter()
                .map(|(pointer, leaf)| (format!("{prefix}{pointer}"), leaf))
                .collect(),
            shown: inner
                .shown
                .into_iter()
                .map(|(pointer, shown)| (format!("{prefix}{pointer}"), shown))
                .collect(),
            written: inner
                .written
                .into_iter()
                .map(|pointer| format!("{prefix}{pointer}"))
                .collect(),
        })))
    }

    pub fn extend(&mut self, other: Self) {
        let Some(other) = other.0 else {
            return;
        };
        let inner = self.inner_mut();
        inner.pointed.extend(other.pointed);
        inner.shown.extend(other.shown);
        inner.written.extend(other.written);
    }

    pub fn is_empty(&self) -> bool {
        self.0.as_ref().is_none_or(|inner| {
            inner.pointed.is_empty() && inner.shown.is_empty() && inner.written.is_empty()
        })
    }

    /// The marked string leaves of `value` whose text still has the marked
    /// digest, by the address of their text, with the path their source was
    /// judged at. An address names a live leaf only while `value` is not
    /// rewritten; the walker takes each one once, as it reaches the leaf.
    pub(super) fn resolve(
        &self,
        value: &Value,
    ) -> HashMap<usize, &str, foldhash::fast::FixedState> {
        self.verified(value)
            .map(|(text, source)| (text.as_ptr() as usize, source))
            .collect()
    }

    /// Each marked leaf of `value` whose text has the marked digest.
    pub(super) fn verified<'s, 'v>(
        &'s self,
        value: &'v Value,
    ) -> impl Iterator<Item = (&'v str, &'s str)> + use<'s, 'v> {
        let pointed = self
            .0
            .iter()
            .flat_map(|inner| inner.pointed.iter())
            .filter_map(|(pointer, leaf)| {
                let text = value.pointer(pointer)?.as_str()?;
                (!text.is_empty() && digest(text) == leaf.digest)
                    .then_some((text, leaf.source.as_str()))
            });
        let shown =
            self.0
                .iter()
                .flat_map(|inner| inner.shown.iter())
                .flat_map(|(pointer, shown)| {
                    let mut leaves = Vec::new();
                    if let Some(data) = value.pointer(pointer) {
                        string_leaves(data, &mut leaves);
                    }
                    leaves.into_iter().filter_map(|text| {
                        let source = shown.get(&digest(text))?;
                        Some((text, source.as_str()))
                    })
                });
        pointed.chain(shown)
    }
}

/// Keys under which a row served as written (structureSearch code shape,
/// lspSearch) shows its file's source or a language server's text about it:
/// hits, declarations, outlines, syntax nodes, hovers, hierarchy parents
/// and library callees. A runtime's own message (an expansion failure, a
/// warning) is never among them.
const SOURCE_TEXT: [&str; 7] = [
    "matches",
    "declarations",
    "symbols",
    "nodes",
    "hover",
    "unexpandedParents",
    "builtinLib",
];

/// Keys that name a place, a call or a note, never source: judged wherever
/// they lie, inside source text too (a hit's `path`, a hover's `path`).
const NEVER_WRITTEN: [&str; 10] = [
    "path",
    "root",
    "dir",
    "workspaceRoot",
    "repoPath",
    "next",
    "related",
    "resume",
    "hints",
    "warnings",
];

/// The JSON pointers (under `at`) of the string leaves of `value`, a row
/// marked as served as written, that show its source as written: the
/// leaves under a [`SOURCE_TEXT`] key, short of a [`NEVER_WRITTEN`] key or a
/// call (`{tool, input}`). Object keys are never among them: a key is the
/// row's own name or the caller's (a metavariable), judged as any.
pub(super) fn written_leaves(value: &Value, at: &str, out: &mut Vec<String>) {
    fn walk(value: &Value, at: &str, source: bool, out: &mut Vec<String>) {
        match value {
            Value::String(_) if source => out.push(at.to_owned()),
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    walk(item, &format!("{at}/{index}"), source, out);
                }
            }
            Value::Object(fields) => {
                let call = fields.get("tool").is_some_and(Value::is_string)
                    && fields.get("input").is_some_and(Value::is_object);
                if call {
                    return;
                }
                for (key, field) in fields {
                    if NEVER_WRITTEN.contains(&key.as_str()) {
                        continue;
                    }
                    let at = format!("{at}/{}", crate::json_pointer::escape(key));
                    walk(
                        field,
                        &at,
                        source || SOURCE_TEXT.contains(&key.as_str()),
                        out,
                    );
                }
            }
            _ => {}
        }
    }
    walk(value, at, false, out);
}

/// Every non-empty string leaf of `value`.
fn string_leaves<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::String(text) if !text.is_empty() => out.push(text),
        Value::Array(items) => items.iter().for_each(|item| string_leaves(item, out)),
        Value::Object(fields) => fields.values().for_each(|field| string_leaves(field, out)),
        _ => {}
    }
}

fn digest(text: &str) -> [u8; 32] {
    sha256_digest(text.as_bytes())
}

mod text;
pub use text::WholePass;
pub use text::{JudgedFiles, JudgedText, meets_written, searched_text};
#[cfg(any(test, feature = "test-support"))]
pub use text::{add_scanned_on_this_thread, scanned_on_this_thread};

#[cfg(test)]
mod tests;
