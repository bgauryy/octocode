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
//! A tool that matches a source as written (structureSearch code shape,
//! lspSearch) marks nothing: what the whole-source judgment of each file it
//! cites hides is hidden in its row first ([`JudgedText::mask_row`]), and
//! the full gate then judges the row.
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

/// The marked leaves of one value: by JSON pointer, and by text under a
/// pointer (each set of shown texts with the pointer of the data it marks).
/// Boxed when non-empty so unjudged rows carry one pointer (`8` B) on stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JudgedLeaves(Option<Box<JudgedLeavesInner>>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct JudgedLeavesInner {
    pointed: Vec<(String, JudgedLeaf)>,
    shown: Vec<(String, Shown)>,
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
        })))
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
        })))
    }

    pub fn extend(&mut self, other: Self) {
        let Some(other) = other.0 else {
            return;
        };
        let inner = self.inner_mut();
        inner.pointed.extend(other.pointed);
        inner.shown.extend(other.shown);
    }

    pub fn is_empty(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|inner| inner.pointed.is_empty() && inner.shown.is_empty())
    }

    /// These marks placed in `value`, for one walk of it.
    pub(super) fn marks(&self, value: &Value) -> Marks<'_> {
        let mut marks = Marks::default();
        let Some(inner) = &self.0 else {
            return marks;
        };
        for (pointer, leaf) in &inner.pointed {
            if let Some(at) = value.pointer(pointer) {
                marks.pointed.insert(address(at), leaf);
            }
        }
        for (pointer, shown) in &inner.shown {
            if let Some(at) = value.pointer(pointer) {
                marks.shown.entry(address(at)).or_default().push(shown);
            }
        }
        marks
    }
}

/// Where a value sits. It names that value only while nothing around it
/// moves; a mark found at a reused address still has to match its digest.
fn address(value: &Value) -> usize {
    std::ptr::from_ref(value) as usize
}

/// The marks of one value while it is walked: what each marked place holds,
/// taken once as the walk enters it, and what the places around the walk
/// mark. A mark holds only for a text with the marked digest.
#[derive(Default)]
pub(super) struct Marks<'s> {
    pointed: HashMap<usize, &'s JudgedLeaf, foldhash::fast::FixedState>,
    shown: HashMap<usize, Vec<&'s Shown>, foldhash::fast::FixedState>,
    /// The mark of the leaf just entered.
    leaf: Option<&'s JudgedLeaf>,
    /// The shown texts of every marked place the walk is in.
    within: Vec<&'s Shown>,
}

impl<'s> Marks<'s> {
    /// Enters `value`; what [`Self::leave`] takes to leave it.
    pub(super) fn enter(&mut self, value: &Value) -> usize {
        let outside = self.within.len();
        if !self.pointed.is_empty() {
            self.leaf = self.pointed.remove(&address(value));
        }
        if !self.shown.is_empty()
            && let Some(shown) = self.shown.remove(&address(value))
        {
            self.within.extend(shown);
        }
        outside
    }

    pub(super) fn leave(&mut self, outside: usize) {
        while self.within.len() > outside {
            self.within.pop();
        }
    }

    /// The path the source of `text`, the leaf being walked, was judged at;
    /// `None` for a leaf no mark holds for.
    pub(super) fn of(&mut self, text: &str) -> Option<&'s str> {
        let leaf = self.leaf.take();
        if text.is_empty() || (leaf.is_none() && self.within.is_empty()) {
            return None;
        }
        let digest = digest(text);
        leaf.filter(|leaf| leaf.digest == digest)
            .map(|leaf| leaf.source.as_str())
            .or_else(|| {
                self.within
                    .iter()
                    .find_map(|shown| shown.get(&digest).map(String::as_str))
            })
    }
}

fn digest(text: &str) -> [u8; 32] {
    sha256_digest(text.as_bytes())
}

mod text;
pub use text::WholePass;
pub use text::{
    JudgedFiles, JudgedText, hide_repeats, is_call, meets_written, searched_text, withhold_text,
};
#[cfg(any(test, feature = "test-support"))]
pub use text::{add_scanned_on_this_thread, scanned_on_this_thread};

#[cfg(test)]
mod tests;
