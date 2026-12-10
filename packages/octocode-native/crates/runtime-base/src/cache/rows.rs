//! Ordered JSON rows kept as an immutable manifest plus row chunks, so a
//! page reads its window by decoding only the chunks that intersect it.
//!
//! A set is stored under one [`CacheKey`] as a manifest: the key's identity,
//! the row count and, for each chunk, its first row, row count, byte length
//! and content digest. The chunks are separate entries in the same store
//! directory, addressed by their digest under `<namespace>-chunk` and the
//! key's scope, so a chunk is never read for another scope. The writer
//! stores every chunk first and the manifest last: a reader finds a complete
//! manifest or none, and chunks without one are unreachable leftovers the
//! store's own lifetime and byte budget remove. A set whose chunk is gone
//! (expired, evicted, damaged) reads as absent, never as a short set.
//!
//! A chunk holds about [`CHUNKS_PER_BUDGET`]th of the store's byte budget; a
//! row heavier than that is a chunk of its own and stays whole. A set heavier
//! than the whole budget is not stored.
use super::{CacheClass, CacheConfig, CacheKey, CompressedCodec, DiskCodec, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How many chunks the byte budget holds at most: a chunk's target size is
/// the budget divided by this.
const CHUNKS_PER_BUDGET: u64 = 256;

/// Raw bytes: a chunk is its JSON text as written, framed by [`CompressedCodec`].
pub(crate) struct BytesCodec;

impl DiskCodec<Vec<u8>> for BytesCodec {
    fn encode(value: &Vec<u8>, _limit: u64) -> Option<Vec<u8>> {
        Some(value.clone())
    }

    fn decode(bytes: &[u8], _limit: u64) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChunkRef {
    start: usize,
    rows: usize,
    bytes: usize,
    digest: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    namespace: String,
    scope: String,
    resource: String,
    total: usize,
    chunks: Vec<ChunkRef>,
    /// How the set ages, as its writer stored every part: a read restarts
    /// the chunks it does not decode only as often as their class needs.
    /// Absent in a manifest an older build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    class: Option<CacheClass>,
}

impl Manifest {
    /// Whether this manifest is the one stored under `key` and is
    /// consistent: contiguous chunks that add up to `total`.
    fn describes(&self, key: &CacheKey) -> bool {
        let mut next = 0;
        for chunk in &self.chunks {
            if chunk.start != next || chunk.rows == 0 {
                return false;
            }
            next += chunk.rows;
        }
        self.namespace == key.namespace
            && self.scope == key.scope
            && self.resource == key.resource
            && next == self.total
    }
}

/// The rows of one window and the size of the set they come from.
#[derive(Debug, Eq, PartialEq)]
pub struct RowWindow {
    pub total: usize,
    /// The index of the first row returned (the requested start, within the set).
    pub start: usize,
    pub rows: Vec<Value>,
}

/// What reads of one [`RowStore`] decoded so far.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RowWork {
    pub chunks: usize,
    pub rows: usize,
    pub bytes: usize,
}

/// Retained row sets, readable by window.
pub struct RowStore {
    config: CacheConfig,
    manifests: Store<Manifest, CompressedCodec>,
    chunks: Store<Vec<u8>, CompressedCodec<BytesCodec>>,
    chunk_reads: AtomicUsize,
    row_reads: AtomicUsize,
    byte_reads: AtomicUsize,
}

impl RowStore {
    /// `disk: None` keeps the sets in this process only.
    pub fn new(config: CacheConfig, disk: Option<PathBuf>) -> Self {
        Self {
            manifests: Store::new(config.clone(), disk.clone()),
            chunks: Store::new(config.clone(), disk),
            config,
            chunk_reads: AtomicUsize::new(0),
            row_reads: AtomicUsize::new(0),
            byte_reads: AtomicUsize::new(0),
        }
    }

    pub fn clear_memory(&self) {
        self.manifests.clear_memory();
        self.chunks.clear_memory();
    }

    /// What this store's reads have decoded.
    pub fn work(&self) -> RowWork {
        RowWork {
            chunks: self.chunk_reads.load(Ordering::Relaxed),
            rows: self.row_reads.load(Ordering::Relaxed),
            bytes: self.byte_reads.load(Ordering::Relaxed),
        }
    }

    fn target_bytes(&self) -> usize {
        usize::try_from((self.config.disk_bytes / CHUNKS_PER_BUDGET).max(1)).unwrap_or(usize::MAX)
    }

    fn chunk_key(key: &CacheKey, digest: &str) -> CacheKey {
        CacheKey {
            namespace: format!("{}-chunk", key.namespace),
            scope: key.scope.clone(),
            resource: digest.to_owned(),
        }
    }

    /// Store `rows` under `key`: chunks first, then the manifest. False when
    /// the set was not kept (heavier than the budget, or a store refused a
    /// part); nothing is then reachable under `key`.
    pub fn put(&self, key: &CacheKey, rows: &[Value], class: CacheClass) -> bool {
        let target = self.target_bytes();
        let mut chunks = Vec::new();
        let mut sealed: Vec<Vec<u8>> = Vec::new();
        let mut total_bytes = 0usize;
        let mut pending = Vec::new();
        let mut pending_rows = 0usize;
        let mut start = 0usize;
        // Close the open chunk: its text, digest and place in the set.
        let mut close = |pending: &mut Vec<u8>, pending_rows: &mut usize| -> bool {
            pending.push(b']');
            total_bytes = total_bytes.saturating_add(pending.len());
            if total_bytes as u64 > self.config.disk_bytes {
                return false;
            }
            chunks.push(ChunkRef {
                start,
                rows: *pending_rows,
                bytes: pending.len(),
                digest: octocode_engine::digest::sha256(pending),
            });
            start += *pending_rows;
            *pending_rows = 0;
            sealed.push(std::mem::take(pending));
            true
        };
        for row in rows {
            let Ok(text) = serde_json::to_vec(row) else {
                return false;
            };
            // A row that would overfill the open chunk starts the next one;
            // one over the target by itself is a chunk alone.
            if pending_rows > 0
                && pending.len() + text.len() + 2 > target
                && !close(&mut pending, &mut pending_rows)
            {
                return false;
            }
            pending.push(if pending_rows == 0 { b'[' } else { b',' });
            pending.extend_from_slice(&text);
            pending_rows += 1;
        }
        if pending_rows > 0 && !close(&mut pending, &mut pending_rows) {
            return false;
        }
        for (chunk, bytes) in chunks.iter().zip(sealed) {
            let length = bytes.len();
            let (_, kept) = self.chunks.put_confirmed(
                Self::chunk_key(key, &chunk.digest),
                bytes,
                length,
                class,
            );
            if !kept {
                return false;
            }
        }
        let manifest = Manifest {
            namespace: key.namespace.clone(),
            scope: key.scope.clone(),
            resource: key.resource.clone(),
            total: rows.len(),
            chunks,
            class: Some(class),
        };
        let size = serde_json::to_vec(&manifest).map_or(usize::MAX, |bytes| bytes.len());
        self.manifests
            .put_confirmed(key.clone(), manifest, size, class)
            .1
    }

    /// The rows `start..end` of the set under `key` (both clamped to the set),
    /// decoding only the chunks that intersect them. `None` when no complete
    /// set is retained: absent, expired, evicted or damaged.
    pub fn window(&self, key: &CacheKey, start: usize, end: usize) -> Option<RowWindow> {
        let manifest = self.manifests.get(key)?.value;
        if !manifest.describes(key) {
            return None;
        }
        let total = manifest.total;
        let start = start.min(total);
        let end = end.min(total).max(start);
        let mut rows = Vec::with_capacity(end - start);
        for chunk in &manifest.chunks {
            let chunk_key = Self::chunk_key(key, &chunk.digest);
            if start == end || chunk.start >= end || chunk.start + chunk.rows <= start {
                // The set lives while any reader uses it, as one entry did.
                let live = match manifest.class {
                    Some(class) => self.chunks.refresh_as(&chunk_key, class),
                    None => self.chunks.refresh(&chunk_key),
                };
                if !live {
                    return None;
                }
                continue;
            }
            let bytes = self.chunks.get(&chunk_key)?.value;
            if bytes.len() != chunk.bytes || octocode_engine::digest::sha256(&bytes) != chunk.digest
            {
                self.chunks.remove(&chunk_key);
                return None;
            }
            let decoded: Vec<Value> = serde_json::from_slice(&bytes).ok()?;
            self.chunk_reads.fetch_add(1, Ordering::Relaxed);
            self.row_reads.fetch_add(decoded.len(), Ordering::Relaxed);
            self.byte_reads.fetch_add(bytes.len(), Ordering::Relaxed);
            if decoded.len() != chunk.rows {
                self.chunks.remove(&chunk_key);
                return None;
            }
            let from = start.saturating_sub(chunk.start);
            let to = (end - chunk.start).min(chunk.rows);
            rows.extend(decoded.into_iter().skip(from).take(to - from));
        }
        Some(RowWindow { total, start, rows })
    }
}
