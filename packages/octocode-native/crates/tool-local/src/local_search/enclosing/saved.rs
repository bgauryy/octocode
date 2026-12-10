//! Declaration outlines kept across processes without their source
//! (`cache/structural-outlines` under the Octocode home): a cold process
//! outlining a text an earlier one outlined reads the outline back instead
//! of parsing it again.
//!
//! An entry holds coordinates and kinds only. A declaration's name is kept
//! as the byte range of a slice of the text equal to it, rebuilt from the
//! text in memory, so no source text or identifier reaches the disk; an
//! outline with a name the text does not spell is not kept. The key is the
//! text's digest, the path that reads it (its grammar) and the build, which
//! fixes the grammars and extractors. An entry whose ranges do not fit the
//! text it is read for (past its end, off a char boundary) is a miss: the
//! text is parsed again.
//!
//! Persistent storage only: the runtime gives a store only where local
//! results are saved and caching is on.
use super::{At, Declaration, Outline};
use octocode_runtime_base::cache::{CacheClass, CacheKey, CompressedCodec, Directory, Store};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const NAMESPACE: &str = "structural-outlines";

/// An entry unused this long is dropped by maintenance; the next parse of
/// its text saves it again.
const UNUSED_RETENTION: CacheClass = octocode_runtime_base::cache::UNUSED_ANSWER_RETENTION;

/// Namespace of the source-free word counts a relevance ranking keeps
/// ([`crate::local_search::executor::WordCounts`]).
const COUNTS_NAMESPACE: &str = "relevance-counts";

/// The store of source-free outlines, and of the word counts a relevance
/// ranking keeps of the unredacted texts it counted (counts and line
/// numbers only).
pub struct SavedOutlines {
    store: Store<Compact, CompressedCodec>,
    counts: Store<crate::local_search::executor::WordCounts, CompressedCodec>,
    /// The build whose grammars and extractors made the outlines.
    build: &'static str,
}

impl std::fmt::Debug for SavedOutlines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedOutlines")
            .field("build", &self.build)
            .finish_non_exhaustive()
    }
}

/// An outline as it is kept: [`Outline`] with each name a byte range.
#[derive(Deserialize, Serialize)]
struct Compact {
    sections: bool,
    spans: Box<[Span]>,
}

/// A [`Declaration`] with its name as the byte range `name` of the text.
#[derive(Deserialize, Serialize)]
struct Span {
    kind: compact_str::CompactString,
    line: u32,
    end: u32,
    from: At,
    to: At,
    name_from: At,
    name_end: At,
    name: (u32, u32),
}

impl SavedOutlines {
    /// The store in `dir` (`Directory::StructuralOutlines`), for outlines
    /// made by `build`.
    #[must_use]
    pub fn new(dir: PathBuf, build: &'static str) -> Self {
        let budget = Directory::StructuralOutlines.budget();
        Self {
            store: Store::new(budget.clone(), Some(dir.clone())),
            counts: Store::new(budget, Some(dir)),
            build,
        }
    }

    /// The word counts kept under `key` (a digest, never a word or a path
    /// in the clear on disk: see [`Self::counts_key`]).
    pub(crate) fn load_counts(
        &self,
        key: &str,
    ) -> Option<std::sync::Arc<crate::local_search::executor::WordCounts>> {
        Some(self.counts.get(&self.counts_key(key))?.value)
    }

    /// Keep `counts` under `key`.
    pub(crate) fn save_counts(
        &self,
        key: &str,
        counts: &crate::local_search::executor::WordCounts,
    ) {
        self.counts.put_confirmed(
            self.counts_key(key),
            counts.clone(),
            std::mem::size_of_val(counts)
                + counts.counts.len() * std::mem::size_of::<u32>()
                + counts.lines.len() * std::mem::size_of::<(u32, u64, u64)>(),
            UNUSED_RETENTION,
        );
    }

    /// The store key of a count's `key`: its digest, so the path and the
    /// question's words it names never reach the disk.
    fn counts_key(&self, key: &str) -> CacheKey {
        CacheKey {
            namespace: COUNTS_NAMESPACE.to_owned(),
            scope: self.build.to_owned(),
            resource: hex::encode(octocode_engine::digest::sha256_digest(key.as_bytes())),
        }
    }

    fn key(&self, digest: &str, path: &str) -> CacheKey {
        CacheKey {
            namespace: NAMESPACE.to_owned(),
            scope: self.build.to_owned(),
            // A digest's spelling has one length: nothing else ends it.
            resource: format!("{digest}{path}"),
        }
    }

    /// The outline kept for `source` (whose digest is `digest`) read from
    /// `path`, its names sliced from `source`; `None` when none is kept or
    /// the kept one does not fit `source`.
    pub(super) fn load(&self, digest: &str, path: &str, source: &str) -> Option<Outline> {
        let kept = self.store.get(&self.key(digest, path))?;
        let declarations = kept
            .value
            .spans
            .iter()
            .map(|span| {
                let (start, end) = (span.name.0 as usize, span.name.1 as usize);
                Some(Declaration {
                    kind: span.kind.clone(),
                    name: source.get(start..end)?.into(),
                    line: span.line,
                    end: span.end,
                    from: span.from,
                    to: span.to,
                    name_from: span.name_from,
                    name_end: span.name_end,
                })
            })
            .collect::<Option<Vec<_>>>()?
            .into_boxed_slice();
        Some(Outline {
            declarations,
            sections: kept.value.sections,
            whole: true,
        })
    }

    /// Keep `outline`, the whole outline of `source` read from `path`,
    /// unless a name is no slice of `source`.
    pub(super) fn save(&self, digest: &str, path: &str, source: &str, outline: &Outline) {
        if !outline.whole {
            return;
        }
        let Some(compact) = Compact::of(source, outline) else {
            return;
        };
        let bytes = std::mem::size_of::<Compact>()
            + compact.spans.len() * std::mem::size_of::<Span>()
            + compact
                .spans
                .iter()
                .map(|span| {
                    if span.kind.is_heap_allocated() {
                        span.kind.capacity()
                    } else {
                        0
                    }
                })
                .sum::<usize>();
        self.store
            .put_confirmed(self.key(digest, path), compact, bytes, UNUSED_RETENTION);
    }
}

impl Compact {
    fn of(source: &str, outline: &Outline) -> Option<Self> {
        let starts = line_starts(source);
        let spans = outline
            .declarations
            .iter()
            .map(|declaration| {
                Some(Span {
                    kind: declaration.kind.clone(),
                    line: declaration.line,
                    end: declaration.end,
                    from: declaration.from,
                    to: declaration.to,
                    name_from: declaration.name_from,
                    name_end: declaration.name_end,
                    name: name_range(source, &starts, declaration)?,
                })
            })
            .collect::<Option<Vec<_>>>()?
            .into_boxed_slice();
        Some(Self {
            sections: outline.sections,
            spans,
        })
    }
}

/// The byte where each 1-based line of `source` starts, at index line − 1:
/// the lines hit positions count bytes on.
fn line_starts(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(memchr::memchr_iter(b'\n', source.as_bytes()).map(|newline| newline + 1))
        .collect()
}

/// A byte range of `source` spelling `declaration`'s name: where its name
/// position starts when the name is written there, else its first
/// occurrence; `None` when `source` never spells it.
fn name_range(source: &str, starts: &[usize], declaration: &Declaration) -> Option<(u32, u32)> {
    let name = declaration.name.as_str();
    let (line, byte) = declaration.name_from;
    let at = starts
        .get((line as usize).checked_sub(1)?)
        .map(|start| start + byte as usize)
        .filter(|&at| source.get(at..at + name.len()) == Some(name))
        .or_else(|| source.find(name))?;
    Some((
        u32::try_from(at).ok()?,
        u32::try_from(at + name.len()).ok()?,
    ))
}

#[cfg(test)]
mod tests;
