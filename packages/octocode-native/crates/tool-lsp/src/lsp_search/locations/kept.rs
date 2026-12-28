//! A location walk's answer, computed once and kept for its later pages.
//!
//! Page 1 computes the whole answer: the server's locations, each row shown
//! as served (its enclosing declaration, its context window, a byte window
//! of an oversized one, the `through` of each site), priced, and the
//! digest of each file the rows name. A later page is cut from that kept
//! answer, by the rows its snapshot left (`rest-<count>:<digest>`): it asks
//! the server nothing and recomputes nothing, and it is stale only when a
//! file of a row not yet served no longer holds the text the answer was
//! built from. A walk whose answer is no longer kept (another process, an
//! evicted entry) recomputes its page and checks the rows it left instead
//! ([`super::snapshots::rest_start`]).
//!
//! What page 1 says about the whole answer is said there once: its warnings
//! and related calls. A later page repeats only the short facts a reader of
//! that page acts on ([`REPLAYED`]): which engine answered (`lsp`), whether
//! the answer is partial and why, its coverage, and the continuations into
//! the rest of the answer (an importer window's lead). A first page partial
//! for a reason a retry may close (the server still indexing, a failed
//! request) is not kept: its later pages recompute.
use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Kept walks against the one process budget, by the snapshot each next page
/// pins and the read policy. Continuation state (never reusable cache) so
/// `storage.cache = false` still preserves Page 1's walk for Page 2+.
static WALKS: octocode_tools_shared::page_memo::PageMemo<Arc<Walked>> =
    octocode_tools_shared::page_memo::PageMemo::new();

/// One computed location answer.
pub(super) struct Walked {
    pub(super) kind: String,
    pub(super) provider: String,
    pub(super) salt: Option<String>,
    pub(super) budget: usize,
    /// The files view: file summaries are the rows.
    pub(super) grouped: bool,
    /// An explicit context window: rows are shown as asked, never capped.
    pub(super) context: bool,
    /// The server's locations, as the answer's totals count them.
    pub(super) locations: Vec<Value>,
    /// The rows, each shown as served, in page order.
    pub(super) entries: Vec<Value>,
    /// The byte window each row was cut to, by row.
    pub(super) windows: Vec<Option<byte_window::Windowed>>,
    pub(super) sizes: Vec<usize>,
    /// Sites whose target the server did not say (`through` unresolved).
    pub(super) unresolved: usize,
    /// The digest of each file the rows name, as the answer read it, and
    /// the stamp the file had before that read.
    pub(super) digests: BTreeMap<String, FileRead>,
    /// What page 1's finished row says of the whole answer ([`REPLAYED`]),
    /// once it is settled ([`settle_walk`]).
    pub(super) replay: std::sync::Mutex<Option<serde_json::Map<String, Value>>>,
}

/// The fields of page 1's finished row a later page repeats so warm `WALKS`
/// replays match a fresh cross-process recompute (CLI = MCP parity).
const REPLAYED: [&str; 6] = [
    "lsp",
    "isPartial",
    "partialReasons",
    "coverage",
    "workspaceRoot",
    "warnings",
];

/// The `next` channels of page 1 that are the page's own, never repeated.
fn own_channel(key: &str) -> bool {
    key == "nextPage" || key.starts_with("readDeclaration") || key == "sourceDefinition"
}

/// Partial reasons a later request may not repeat: a walk partial for one
/// is not kept.
const TRANSIENT: [&str; 6] = [
    "languageServerIndexing",
    "cancelled",
    "serverUnhealthy",
    "importerScanFailed",
    "importerRequestFailed",
    "callHierarchyExpansionFailed",
];

fn digest(text: &str) -> String {
    octocode_engine::digest::sha256(text.as_bytes())
}

/// What the answer read of one file: the digest of its text (empty when
/// unreadable) and the settled stamp the file had before that read.
pub(super) struct FileRead {
    digest: String,
    stamp: Option<octocode_engine::stamp::SourceStamp>,
}

impl Walked {
    /// The digests of the files `entries` name, from the texts `sources` read
    /// (the files side by side), each with the stamp its read was taken at.
    pub(super) async fn file_digests(
        entries: &[Value],
        sources: &mut SourceCache<'_>,
    ) -> BTreeMap<String, FileRead> {
        let mut paths = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for path in entries.iter().filter_map(row_path) {
            if seen.insert(path.clone()) {
                paths.push(path);
            }
        }
        sources.read_all(paths.iter().map(String::as_str)).await;
        let mut digests = BTreeMap::new();
        for path in paths {
            let read = sources.get(&path).await;
            let read = FileRead {
                digest: read
                    .as_ref()
                    .map_or_else(String::new, |source| digest(&source.content)),
                stamp: read.and_then(|source| source.stamp),
            };
            digests.insert(path, read);
        }
        digests
    }

    /// Whether every file of the rows from `start` on holds the text this
    /// answer read: a file that still has the stamp it had before the
    /// answer's read is not read again (one stat, after the read-policy
    /// check); any other is read and its digest compared.
    async fn unserved_unchanged(&self, start: usize, sources: &mut SourceCache<'_>) -> bool {
        let mut checked = std::collections::HashSet::new();
        let mut unproven = Vec::new();
        for entry in self.entries.get(start..).unwrap_or_default() {
            let Some(path) = row_path(entry) else {
                continue;
            };
            if !checked.insert(path.clone()) {
                continue;
            }
            let Some(read) = self.digests.get(&path) else {
                return false;
            };
            if read
                .stamp
                .as_ref()
                .is_some_and(|stamp| sources.still_stamped(&path, stamp))
            {
                continue;
            }
            unproven.push(path);
        }
        sources.read_all(unproven.iter().map(String::as_str)).await;
        for path in unproven {
            let now = sources
                .get(&path)
                .await
                .map_or_else(String::new, |source| digest(&source.content));
            if self.digests.get(&path).map(|read| &read.digest) != Some(&now) {
                return false;
            }
        }
        true
    }

    fn bytes(&self) -> usize {
        let rows = |values: &[Value]| {
            values
                .iter()
                .map(octocode_engine::json_size::heap_bytes)
                .sum::<usize>()
        };
        std::mem::size_of::<Self>()
            .saturating_add(rows(&self.locations))
            .saturating_add(rows(&self.entries))
            .saturating_add(self.sizes.len() * std::mem::size_of::<usize>())
            .saturating_add(self.digests.len() * (160 + std::mem::size_of::<FileRead>()))
    }
}

/// The file a row names: a location's `uri`, a file summary's `path`.
fn row_path(entry: &Value) -> Option<String> {
    entry
        .get("uri")
        .and_then(Value::as_str)
        .map(uri_to_path)
        .or_else(|| entry.get("path").and_then(Value::as_str).map(str::to_owned))
}

/// Two homes can share a worker and produce the same location snapshot.
/// PageMemo checks the policy on read, but replaces by key on write.
/// Scope replacement and eviction to the walk that issued this page.
fn walk_key(snapshot: &str, policy: &str) -> String {
    format!("{snapshot}\n{policy}")
}

/// Keep `walked` for the page `row` offers next, under `policy`.
pub(super) fn keep(row: &Value, walked: &Arc<Walked>, policy: &str) {
    let Some(snapshot) = row
        .pointer("/next/nextPage/input/queries/0/snapshot")
        .and_then(Value::as_str)
    else {
        return;
    };
    WALKS.put(
        walk_key(snapshot, policy),
        policy.to_owned(),
        walked.bytes(),
        Arc::clone(walked),
    );
}

/// A later page of a location walk cut from its kept answer (see the module
/// docs): `None` when the query is no such page or its answer is not kept
/// here; a stale row when a file of a row not yet served changed.
pub(in super::super) async fn later_page(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
) -> Option<Value> {
    if lsp_search_query::page(query).unwrap_or(1) <= 1 {
        return None;
    }
    let pinned = lsp_search_query::snapshot(query)?;
    let policy = sources.policy().identity();
    let key = walk_key(pinned, &policy);
    let walked = WALKS.get(&key, &policy, Arc::clone)?;
    let start = snapshots::pinned_start(pinned, walked.entries.len())?;
    if !walked.unserved_unchanged(start, sources).await {
        WALKS.evict(&key);
        return Some(snapshot_changed(query));
    }
    let mut row = page_of(query, sources, &walked, start).await;
    let replay = walked
        .replay
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    for (key, value) in replay.into_iter().flatten() {
        if key == "next" {
            for (channel, call) in value.as_object().into_iter().flatten() {
                octocode_runtime_base::response::result::set_next(&mut row, channel, call.clone());
            }
        } else {
            row[key] = value;
        }
    }
    keep(&row, &walked, &policy);
    Some(row)
}

/// Settle the walk page 1's finished `row` keeps for its next page under
/// `policy`: note what its later pages repeat ([`REPLAYED`]), or drop it
/// when the row is partial for a reason a retry may close.
pub(in super::super) fn settle_walk(row: &Value, policy: &str) {
    let Some(snapshot) = row
        .pointer("/next/nextPage/input/queries/0/snapshot")
        .and_then(Value::as_str)
    else {
        return;
    };
    let transient = row["partialReasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|reason| TRANSIENT.contains(&reason));
    let key = walk_key(snapshot, policy);
    if transient {
        WALKS.evict(&key);
        return;
    }
    let Some(walked) = WALKS.get(&key, policy, Arc::clone) else {
        return;
    };
    let mut replay = serde_json::Map::new();
    for key in REPLAYED {
        if let Some(value) = row.get(key) {
            replay.insert(key.to_owned(), value.clone());
        }
    }
    let channels = row["next"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !own_channel(key))
        .map(|(key, call)| (key.clone(), call.clone()))
        .collect::<serde_json::Map<_, _>>();
    if !channels.is_empty() {
        replay.insert("next".to_owned(), Value::Object(channels));
    }
    let mut slot = walked
        .replay
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.is_none() {
        *slot = Some(replay);
    }
}

#[cfg(test)]
mod tests;
