//! The view a read's first page built, kept for the pages its cursor
//! continues. A continuation page of the same source bytes and the same
//! read replays the kept view and only cuts its page: no second decode,
//! source-wide secret scan, extraction or outline.
//!
//! Exactness: a value is keyed by the digest of the source bytes the page
//! was built from and by everything else that shaped the view (the read
//! without its page position, both paths, whether the bytes start inside
//! the file, and the scanner). Each page digests the bytes it read before it
//! looks a value up, and a cursor whose snapshot names other bytes ends as
//! a stale snapshot before any lookup, so a changed file never replays.
//!
//! Secrets: a kept view was built from a source redacted whole before any
//! view or window existed (`prepare_source`), so a replayed page is cut from
//! the same redacted view a cold read builds, and equals it. The key holds
//! the scanner's limits, so a scan that reads the source differently never
//! replays another's view.
//!
//! Lifetime: a value is kept only by a page that issues a next page, and
//! lives as issued continuation state does ([`PageMemo`]): in process
//! memory only, weighed against the process budget, never written to disk.
//! A one-page read keeps nothing, and a fresh read (no page position) never
//! replays.
//!
//! [`ScannedSource`] is the fresh read's side: the source a range or match
//! read scanned whole, for the next such read of the same bytes. Its key holds
//! all a scan depends on besides the bytes: redaction reads the path (the same
//! bytes redact `password:` lines in `a.yaml` and not in `a.rs`), so a digest
//! alone would serve one file's text for the other.
use super::extraction::Extraction;
use super::prepare::Source;
use super::types::{LocalFetchResult, SourceFacts};
use super::view::View;
use crate::page_memo::{Leading, PageMemo, Turn};
use crate::source_view::local_fetch_query;
use octocode_contract_types::LocalFetchQuery;
use octocode_runtime_base::security::scan::ContentScan;
use std::sync::Arc;

/// A first page's view of its source, as every later page cuts from it.
pub(super) struct Kept {
    pub(super) source: Source<'static>,
    pub(super) ext: Extraction,
    pub(super) view: View,
}

/// Kept views, weighed in estimated bytes against the one process budget
/// ([`octocode_engine::memory::MEMORY`]); a view over all of it is not kept (its pages
/// rebuild it).
static STORE: PageMemo<Arc<Kept>> = PageMemo::new();

/// Whole scanned sources, weighed against the same budget; a source over all
/// of it is not kept (the next read scans again).
pub(super) type Scans = PageMemo<Arc<Source<'static>>>;
static SCANNED: Scans = PageMemo::reusable();

/// The store key of a value: the source digest and the policy that shaped
/// it, so two reads of the same bytes (another view, another path) each
/// keep their own value instead of evicting each other's.
fn key(sha256: &str, policy: &str) -> String {
    format!("{sha256}\n{policy}")
}

/// What shaped a view besides the source bytes: both paths, whether the bytes
/// start inside the file, the scanner and the limits it reads a source at,
/// and the read when the view depends on it.
fn policy<S: ContentScan>(
    read: Option<&LocalFetchQuery>,
    paths: (&std::path::Path, &str),
    facts: &SourceFacts,
    security: &S,
) -> Option<String> {
    serde_json::to_string(&serde_json::json!({
        "read": read,
        "sourcePath": paths.0,
        "providerPath": paths.1,
        "interior": facts.interior,
        "local": facts.local_file,
        "scan": std::any::type_name::<S>(),
        "limits": format!("{:?}", security.limits()),
    }))
    .ok()
}

/// What keys a whole source's scan: its digest and everything else redaction
/// reads.
pub(super) struct ScannedSource<'a> {
    store: &'a Scans,
    sha256: String,
    policy: String,
    retains: bool,
}

impl<'a> ScannedSource<'a> {
    /// The key of a whole-source read of `sha256` bytes (`None` for a streamed
    /// byte-origin window or `symbols`, whose outline always scans fresh).
    /// `compact`, `ranges`, and `matchString` reads retain their scanned source
    /// for follow-up reads; plain `content` reads probe an already-retained
    /// scan without copying an unretained whole file.
    pub(super) fn of<S: ContentScan>(
        batch: Option<&'a Scans>,
        q: &LocalFetchQuery,
        sha256: &str,
        paths: (&std::path::Path, &str),
        facts: &SourceFacts,
        security: &S,
    ) -> Option<Self> {
        if facts.byte_origin.is_some()
            || local_fetch_query::view(q) == octocode_contract_types::ReadView::Symbols
        {
            return None;
        }
        let retains = local_fetch_query::has_matches(q)
            || local_fetch_query::has_ranges(q)
            || local_fetch_query::view(q) == octocode_contract_types::ReadView::Compact;
        let store = if octocode_io::memo::is_cache_bypassed() {
            batch?
        } else {
            &SCANNED
        };
        Some(Self {
            store,
            sha256: sha256.to_owned(),
            policy: policy(None, paths, facts, security)?,
            retains,
        })
    }

    /// Share preparation, never a row's selection or errors. Recheck after
    /// winning a flight: another reader may have populated it after our miss.
    pub(super) fn read(
        &self,
        q: &LocalFetchQuery,
        stop: &dyn Fn() -> bool,
    ) -> (Option<Arc<Source<'static>>>, Option<Leading<'a>>) {
        if local_fetch_query::snapshot(q).is_some_and(|snapshot| snapshot != self.sha256) {
            return (None, None);
        }
        let key = key(&self.sha256, &self.policy);
        let lookup = || self.store.get(&key, &self.policy, Arc::clone);
        loop {
            let hit = lookup();
            if hit.is_some() || !self.retains {
                return (hit, None);
            }
            match self.store.turn(&key, stop) {
                Turn::Landed => continue,
                Turn::Stopped => return (None, None),
                Turn::Lead(lead) => return (lookup(), Some(lead)),
            }
        }
    }

    /// Keep `source`, as the scan left it, for the next read of these bytes.
    pub(super) fn keep(self, source: &Source<'_>) {
        if !self.retains {
            return;
        }
        let weight = source_weight(source);
        let kept = owned(source.shared());
        self.store.put(
            key(&self.sha256, &self.policy),
            self.policy,
            weight,
            Arc::new(kept),
        );
    }
}

/// What keys a read's kept view: the source digest and the read's policy.
pub(super) struct Retention {
    sha256: String,
    policy: String,
}

impl Retention {
    /// The retention of a read of a whole source, or `None` for a read whose
    /// pages another owner continues (a streamed window, whose caller
    /// rewrites its cursor) or a classified read (its plan token owns its
    /// pages).
    pub(super) fn of<S: ContentScan>(
        q: &LocalFetchQuery,
        sha256: &str,
        paths: (&std::path::Path, &str),
        facts: &SourceFacts,
        security: &S,
    ) -> Option<Self> {
        if facts.byte_origin.is_some() {
            return None;
        }
        let mut read = q.clone();
        local_fetch_query::set_progress(&mut read, None);
        local_fetch_query::set_snapshot(&mut read, None).ok()?;
        Some(Self {
            sha256: sha256.to_owned(),
            policy: policy(Some(&read), paths, facts, security)?,
        })
    }

    /// The view kept for this continuation page: only a page with a position
    /// whose snapshot, if any, names these bytes (another snapshot is stale).
    pub(super) fn replay(&self, q: &LocalFetchQuery) -> Option<Arc<Kept>> {
        if local_fetch_query::read_progress(q).is_none()
            || local_fetch_query::snapshot(q).is_some_and(|snapshot| snapshot != self.sha256)
        {
            return None;
        }
        STORE.get(&key(&self.sha256, &self.policy), &self.policy, Arc::clone)
    }

    /// Keep the view `result` was cut from when the page continues; every
    /// page cut from it is scanned (see the module note).
    pub(super) fn keep(
        self,
        result: &LocalFetchResult,
        source: Source<'_>,
        ext: Extraction,
        view: View,
    ) {
        let continues = result
            .next
            .as_ref()
            .is_some_and(|next| next.continue_window.is_some());
        if !continues {
            return;
        }
        let source = owned(source);
        let weight = source_weight(&source)
            + view.text.len()
            + ext.text.len()
            + std::mem::size_of::<usize>()
                * (ext.source_lines.as_ref().map_or(0, Vec::len)
                    + ext.matched_lines.len()
                    + 2 * ext.match_windows.len());
        STORE.put(
            key(&self.sha256, &self.policy),
            self.policy,
            weight,
            Arc::new(Kept { source, ext, view }),
        );
    }
}

/// Bytes retained by a source, charging any shared line index in full so
/// either store can keep it after the other releases its reference.
fn source_weight(source: &Source<'_>) -> usize {
    source.text.len()
        + source
            .offsets
            .as_ref()
            .map_or(0, |offsets| offsets.weight())
        + std::mem::size_of::<(usize, usize)>() * source.redacted_lines.len()
}

/// `source` holding its own text and sharing its existing line index.
fn owned(source: Source<'_>) -> Source<'static> {
    Source {
        sha256: source.sha256,
        text: std::borrow::Cow::Owned(source.text.into_owned()),
        bytes: source.bytes,
        total_lines: source.total_lines,
        offsets: source.offsets,
        key_blocks_redacted: source.key_blocks_redacted,
        match_redacted: source.match_redacted,
        redacted_lines: source.redacted_lines,
        warnings: source.warnings,
    }
}

/// The keys `store` holds for `sha256`, under any policy.
#[cfg(any(test, feature = "test-support"))]
fn keys_of<V: Send + Sync + 'static>(store: &PageMemo<V>, sha256: &str) -> Vec<String> {
    let prefix = format!("{sha256}\n");
    store
        .contents()
        .0
        .into_iter()
        .filter(|kept| kept.starts_with(&prefix))
        .collect()
}

/// Whether a view is kept for `sha256`.
#[cfg(any(test, feature = "test-support"))]
pub fn holds(sha256: &str) -> bool {
    !keys_of(&STORE, sha256).is_empty()
}

/// Forget the views kept for `sha256`: its next page builds them again, as
/// a cold read does.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_view(sha256: &str) {
    keys_of(&STORE, sha256)
        .iter()
        .for_each(|kept| STORE.evict(kept));
}

/// Forget the scans kept for `sha256`: its next read scans again.
#[cfg(test)]
pub(crate) fn forget_scan(sha256: &str) {
    keys_of(&SCANNED, sha256)
        .iter()
        .for_each(|kept| SCANNED.evict(kept));
}

#[cfg(test)]
mod tests;
