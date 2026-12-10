//! In-memory, [`SourceStamp`]-verified case-folded ASCII trigram candidate
//! filter shared by `localSearch` and `astSearch`.
//!
//! Soundness (zero false negatives):
//! - Only regular, settled (`SourceStamp::settled`), NUL-free, non-UTF16-BOM
//!   files passing [`crate::text::sniff`] (`BinaryVerdict::Text`) up to
//!   [`MAX_INDEXED_FILE_BYTES`] are indexed.
//! - Every indexed trigram is packed from three contiguous ASCII bytes
//!   (`< 0x80`, excluding `\r` and `\n`) folded via `u8::to_ascii_lowercase`.
//! - Under Unicode case-insensitive matching (`fold_unicode`), `'k'`/`'K'` and
//!   `'s'`/`'S'` can match non-ASCII `'K'` (`U+212A`) and `'ſ'` (`U+017F`).
//!   Each entry records `ascii_only`; non-ASCII files evaluate only trigrams
//!   free of `'k'` and `'s'` when `fold_unicode` is active.
//! - Every lookup verifies `entry.stamp == current_stamp`; any edit, rename,
//!   or permission change moves `SourceStamp` and misses cleanly.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use octocode_io::memo::Memo;
use regex_syntax::hir::literal::{ExtractKind, Extractor};

use crate::stamp::SourceStamp;
use crate::text::{BinaryVerdict, has_utf16_bom, sniff};
use crate::types::{CaseRule, PatternSyntax, SearchOutput, TextSearchOptions};

pub mod codec;
mod dir_summary;
pub use codec::{
    IndexPersistence, PACK_MAGIC, PackDirRecord, PackEntryRecord, PackHeader, PackView,
    PersistedFileIndex, PersistedFilter, SubtreeDirEntries, decode_directory_shard,
    decode_subtree_pack, encode_directory_shard, encode_subtree_pack,
};

/// Largest file indexed into [`TRIGRAMS`] (4 MiB — matches whole-source ceiling).
pub const MAX_INDEXED_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Threshold up to which unique trigrams are stored as an exact sorted slice.
const EXACT_TRIGRAM_CAP: usize = 128;

/// Threshold up to which a 1 KiB (8,192-bit) blocked Bloom filter is used.
const MEDIUM_FILE_BYTES: usize = 32 * 1024;

/// Threshold up to which a 4 KiB (32,768-bit) blocked Bloom filter is used;
/// larger files up to [`MAX_INDEXED_FILE_BYTES`] use a 16 KiB (131,072-bit) filter.
const LARGE_FILE_BYTES: usize = 256 * 1024;

/// Maximum alternation branches extracted per required literal clause.
const MAX_CLAUSE_ALTERNATIVES: usize = 64;

/// Maximum trigrams sampled per literal alternative.
const MAX_TRIGRAMS_PER_ALT: usize = 8;

static TRIGRAMS: Memo<String, StampedTrigrams> = Memo::new(&crate::memory::MEMORY).reusable();
static DIR_SUMMARIES: Memo<String, dir_summary::DirSummary> =
    Memo::new(&crate::memory::MEMORY).reusable();
static HAS_ENTRIES: AtomicBool = AtomicBool::new(false);
static NEXT_QUERY_ID: AtomicU64 = AtomicU64::new(1);

const FOLD_LUT: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut b = 0u8;
    while b < 128 {
        if b != b'\r' && b != b'\n' {
            let folded = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
            table[b as usize] = folded;
        }
        b += 1;
    }
    table
};

thread_local! {
    static PATH_SCRATCH: RefCell<String> = const { RefCell::new(String::new()) };
}

#[derive(Clone)]
pub(crate) enum Filter {
    Sorted(Box<[u32]>),
    Bloom1K(Box<[u64; 128]>),
    Bloom4K(Box<[u64; 512]>),
    Bloom16K(Box<[u64; 2048]>),
}

impl Filter {
    fn weight_bytes(&self) -> usize {
        match self {
            Self::Sorted(items) => items.len().saturating_mul(size_of::<u32>()),
            Self::Bloom1K(_) => 128 * size_of::<u64>(),
            Self::Bloom4K(_) => 512 * size_of::<u64>(),
            Self::Bloom16K(_) => 2048 * size_of::<u64>(),
        }
    }

    #[inline]
    fn may_contain(&self, trigram: u32) -> bool {
        match self {
            Self::Sorted(items) => items.binary_search(&trigram).is_ok(),
            Self::Bloom1K(words) => {
                let (slot, mask) = bloom_probe::<128>(trigram);
                (words[slot] & mask) == mask
            }
            Self::Bloom4K(words) => {
                let (slot, mask) = bloom_probe::<512>(trigram);
                (words[slot] & mask) == mask
            }
            Self::Bloom16K(words) => {
                let (slot, mask) = bloom_probe::<2048>(trigram);
                (words[slot] & mask) == mask
            }
        }
    }
}

#[derive(Clone)]
struct StampedTrigrams {
    stamp: SourceStamp,
    ascii_only: bool,
    judged_masked: Option<u32>,
    line_count: Option<u32>,
    sha256: Option<[u8; 32]>,
    filter: Filter,
}

/// One required disjunction `(alt_0 | alt_1 | ...)`: every match of the query
/// must match at least one alternative in every [`Clause`].
#[derive(Clone, Debug)]
struct Clause {
    /// Trigrams per alternative when ASCII-only or case-sensitive.
    ascii_alts: Box<[Box<[u32]>]>,
    /// Trigrams per alternative avoiding `'k'`/`'s'` for Unicode case-folding
    /// over non-ASCII files (`None` when some alternative has no such trigram).
    unicode_safe_alts: Option<Box<[Box<[u32]>]>>,
}

/// Compiled trigram filter for one `localSearch` or `astSearch` query.
#[derive(Clone, Debug)]
pub struct TrigramQuery {
    query_id: u64,
    fold_unicode: bool,
    requires_clean_judged: bool,
    clauses: Box<[Clause]>,
}

#[inline]
fn pack_trigram(b0: u8, b1: u8, b2: u8) -> u32 {
    (u32::from(b0.to_ascii_lowercase()) << 16)
        | (u32::from(b1.to_ascii_lowercase()) << 8)
        | u32::from(b2.to_ascii_lowercase())
}

#[inline]
fn bloom_probe<const WORDS: usize>(trigram: u32) -> (usize, u64) {
    let h = u64::from(trigram).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let slot = (h >> 48) as usize & (WORDS - 1);
    let b0 = ((h >> 30) & 63) as u32;
    let b1 = ((h >> 36) & 63) as u32;
    let b2 = ((h >> 42) & 63) as u32;
    (slot, (1u64 << b0) | (1u64 << b1) | (1u64 << b2))
}

#[inline]
fn is_safe_trigram_byte(b: u8, avoid_kelvin_long_s: bool) -> bool {
    b < 0x80
        && b != b'\r'
        && b != b'\n'
        && (!avoid_kelvin_long_s || !matches!(b, b'k' | b'K' | b's' | b'S'))
}

/// Empirical character rarity weight in source code: rare letters, digits, and
/// identifier separators score highest so Bloom probes reject non-matching
/// files with minimal false positives.
#[inline]
fn byte_rarity(b: u8) -> u16 {
    match b.to_ascii_lowercase() {
        b' ' | b'\t' => 1,
        b'e' | b't' | b'a' | b'o' | b'i' | b'n' | b's' | b'r' => 2,
        b'l' | b'c' | b'u' | b'd' | b'm' => 5,
        b'p' | b'f' | b'g' | b'y' | b'b' | b'h' | b'v' => 9,
        b'k' | b'w' | b'x' | b'j' | b'q' | b'z' => 15,
        b'0'..=b'9' => 14,
        b'_' | b'$' => 11,
        _ => 12,
    }
}

#[inline]
fn trigram_rarity(tri: u32) -> u16 {
    byte_rarity(((tri >> 16) & 0xFF) as u8)
        + byte_rarity(((tri >> 8) & 0xFF) as u8)
        + byte_rarity((tri & 0xFF) as u8)
}

fn extract_literal_trigrams(bytes: &[u8], avoid_kelvin_long_s: bool) -> Option<Box<[u32]>> {
    if bytes.len() < 3 {
        return None;
    }
    let mut all = Vec::new();
    for win in bytes.windows(3) {
        if is_safe_trigram_byte(win[0], avoid_kelvin_long_s)
            && is_safe_trigram_byte(win[1], avoid_kelvin_long_s)
            && is_safe_trigram_byte(win[2], avoid_kelvin_long_s)
        {
            all.push(pack_trigram(win[0], win[1], win[2]));
        }
    }
    if all.is_empty() {
        return None;
    }
    all.sort_unstable();
    all.dedup();
    if all.len() > MAX_TRIGRAMS_PER_ALT {
        // Select the rarest distinct trigrams so Bloom filter probes avoid
        // high-frequency language tokens ("tion", "the", "ing", "fn ").
        all.sort_unstable_by(|&a, &b| trigram_rarity(b).cmp(&trigram_rarity(a)).then(a.cmp(&b)));
        all = all.into_iter().take(MAX_TRIGRAMS_PER_ALT).collect();
        all.sort_unstable();
    }
    Some(all.into_boxed_slice())
}

fn build_clause<'a>(
    literals: impl IntoIterator<Item = &'a [u8]>,
    fold_unicode: bool,
) -> Option<Clause> {
    let mut ascii_alts = Vec::new();
    let mut unicode_alts = fold_unicode.then(Vec::new);
    for lit in literals {
        if ascii_alts.len() >= MAX_CLAUSE_ALTERNATIVES {
            return None;
        }
        ascii_alts.push(extract_literal_trigrams(lit, false)?);
        if let Some(u_alts) = &mut unicode_alts {
            match extract_literal_trigrams(lit, true) {
                Some(tris) => u_alts.push(tris),
                None => unicode_alts = None,
            }
        }
    }
    if ascii_alts.is_empty() {
        return None;
    }
    Some(Clause {
        ascii_alts: ascii_alts.into_boxed_slice(),
        unicode_safe_alts: unicode_alts.map(Vec::into_boxed_slice),
    })
}

/// A byte [`FOLD_LUT`] leaves out of every trigram has its high bit set; a
/// byte it keeps (ASCII, folded) has it clear.
const LEFT_OUT: u32 = 0x80;

/// Calls `found` with each trigram of `bytes`, in order: every window of
/// three bytes, folded, that holds no byte [`FOLD_LUT`] leaves out, packed
/// first byte highest. The window rolls one byte at a time, so each byte is
/// folded once.
#[inline]
fn each_trigram(bytes: &[u8], mut found: impl FnMut(u32)) {
    const HELD: u32 = 0x00FF_FFFF;
    const ANY_LEFT_OUT: u32 = LEFT_OUT << 16 | LEFT_OUT << 8 | LEFT_OUT;
    // Seeded with three left-out bytes: no window ends before the third
    // byte, and none holds a byte from before the first.
    let mut window = ANY_LEFT_OUT;
    for &byte in bytes {
        window = ((window << 8) | u32::from(FOLD_LUT[usize::from(byte)])) & HELD;
        if window & ANY_LEFT_OUT == 0 {
            found(window);
        }
    }
}

fn build_filter(bytes: &[u8]) -> Filter {
    if bytes.len() <= 2048 {
        let mut exact = Vec::with_capacity(bytes.len());
        each_trigram(bytes, |tri| exact.push(tri));
        exact.sort_unstable();
        exact.dedup();
        if exact.len() <= EXACT_TRIGRAM_CAP {
            return Filter::Sorted(exact.into_boxed_slice());
        }
        let mut words = Box::new([0u64; 128]);
        for tri in exact {
            let (slot, mask) = bloom_probe::<128>(tri);
            words[slot] |= mask;
        }
        return Filter::Bloom1K(words);
    }
    if bytes.len() <= MEDIUM_FILE_BYTES {
        let mut words = Box::new([0u64; 128]);
        each_trigram(bytes, |tri| {
            let (slot, mask) = bloom_probe::<128>(tri);
            words[slot] |= mask;
        });
        Filter::Bloom1K(words)
    } else if bytes.len() <= LARGE_FILE_BYTES {
        let mut words = Box::new([0u64; 512]);
        each_trigram(bytes, |tri| {
            let (slot, mask) = bloom_probe::<512>(tri);
            words[slot] |= mask;
        });
        Filter::Bloom4K(words)
    } else {
        let mut words = Box::new([0u64; 2048]);
        each_trigram(bytes, |tri| {
            let (slot, mask) = bloom_probe::<2048>(tri);
            words[slot] |= mask;
        });
        Filter::Bloom16K(words)
    }
}

fn count_raw_lines(bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return 0;
    }
    let newlines = memchr::memchr_iter(b'\n', bytes).count();
    let trailing = usize::from(!bytes.ends_with(b"\n"));
    u32::try_from(newlines.saturating_add(trailing)).unwrap_or(u32::MAX)
}

fn with_path_key<R>(path: &Path, f: impl FnOnce(&str) -> R) -> Option<R> {
    if let Some(s) = path.to_str() {
        return Some(f(s));
    }
    PATH_SCRATCH.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        buf.push_str(&path.to_string_lossy());
        Some(f(buf.as_str()))
    })
}

/// Fast in-memory check whether [`TRIGRAMS`] already holds `(path, settled)`
/// with at least the requested capabilities.
#[must_use]
pub(crate) fn has_entry(path: &Path, settled: SourceStamp, need_judged: bool) -> bool {
    if !HAS_ENTRIES.load(Ordering::Relaxed) {
        return false;
    }
    with_path_key(path, |key| {
        TRIGRAMS.get(key).is_some_and(|hit| {
            hit.value.stamp == settled && (!need_judged || hit.value.judged_masked.is_some())
        })
    })
    .unwrap_or(false)
}

/// Hydrate a validated `v4` subtree `.pack` image into [`TRIGRAMS`]. Returns
/// `false` if `bytes` fails `PackView::parse` (magic, version, `crc32fast`, or
/// section bounds), allowing the caller to unlink a corrupt packfile cleanly.
#[must_use]
pub fn hydrate_subtree_pack(bytes: &[u8]) -> bool {
    let Some(view) = PackView::parse(bytes) else {
        return false;
    };
    if view.entries().is_empty() {
        return true;
    }
    let mut inserted_any = false;
    let mut dir_batch = dir_summary::DirBatchBuilder::default();
    for rec in view.entries() {
        let (Some(dir_str), Some(name_str)) =
            (view.dir_path(rec.dir_index.get()), view.entry_name(rec))
        else {
            return false;
        };
        let mut key = String::with_capacity(dir_str.len() + 1 + name_str.len());
        key.push_str(dir_str);
        if !dir_str.ends_with(std::path::MAIN_SEPARATOR) && !dir_str.ends_with('/') {
            key.push(std::path::MAIN_SEPARATOR);
        }
        key.push_str(name_str);
        let stamp = codec::stamp_of_record(rec);
        let ascii_only = codec::record_ascii_only(rec);
        let rec_masked = codec::record_judged_masked(rec);
        let rec_lines = codec::record_line_count(rec);
        let rec_sha = codec::record_sha256(rec);
        let (skip, merged_masked, merged_lines, merged_sha) = match TRIGRAMS.get(&key) {
            Some(hit) if hit.value.stamp == stamp => {
                let complete = (rec_masked.is_none() || hit.value.judged_masked.is_some())
                    && (rec_lines.is_none() || hit.value.line_count.is_some())
                    && (rec_sha.is_none() || hit.value.sha256.is_some());
                if complete {
                    dir_batch.record(
                        dir_str,
                        name_str,
                        stamp,
                        hit.value.ascii_only,
                        hit.value.judged_masked,
                        &hit.value.filter,
                    );
                }
                (
                    complete,
                    hit.value.judged_masked.or(rec_masked),
                    hit.value.line_count.or(rec_lines),
                    hit.value.sha256.or(rec_sha),
                )
            }
            _ => (false, rec_masked, rec_lines, rec_sha),
        };
        if skip {
            inserted_any = true;
            continue;
        }
        let Some(filter) = view.runtime_filter(rec) else {
            return false;
        };
        dir_batch.record(dir_str, name_str, stamp, ascii_only, merged_masked, &filter);
        let weight = key
            .len()
            .saturating_add(size_of::<StampedTrigrams>())
            .saturating_add(filter.weight_bytes());
        let _ = TRIGRAMS.insert(
            key,
            StampedTrigrams {
                stamp,
                ascii_only,
                judged_masked: merged_masked,
                line_count: merged_lines,
                sha256: merged_sha,
                filter,
            },
            weight,
            None,
        );
        inserted_any = true;
    }
    dir_batch.finish();
    if inserted_any {
        HAS_ENTRIES.store(true, Ordering::Relaxed);
    }
    true
}

/// Hydrate persisted file entries of `parent_dir` into [`TRIGRAMS`].
pub fn hydrate_directory_entries(parent_dir: &Path, entries: Vec<PersistedFileIndex>) {
    if entries.is_empty() {
        return;
    }
    let parent_str = parent_dir.to_str();
    let mut dir_batch = dir_summary::DirBatchBuilder::default();
    for entry in entries {
        let full_path = parent_dir.join(&entry.file_name);
        let key = full_path.to_string_lossy().into_owned();
        if let Some(hit) = TRIGRAMS.get(&key)
            && hit.value.stamp == entry.stamp
        {
            if let Some(dir_s) = parent_str {
                dir_batch.record(
                    dir_s,
                    &entry.file_name,
                    entry.stamp,
                    hit.value.ascii_only,
                    hit.value.judged_masked,
                    &hit.value.filter,
                );
            }
            continue;
        }
        let filter = Filter::from(entry.filter);
        if let Some(dir_s) = parent_str {
            dir_batch.record(
                dir_s,
                &entry.file_name,
                entry.stamp,
                entry.ascii_only,
                entry.judged_masked,
                &filter,
            );
        }
        let weight = key
            .len()
            .saturating_add(size_of::<StampedTrigrams>())
            .saturating_add(filter.weight_bytes());
        let _ = TRIGRAMS.insert(
            key,
            StampedTrigrams {
                stamp: entry.stamp,
                ascii_only: entry.ascii_only,
                judged_masked: entry.judged_masked,
                line_count: entry.line_count,
                sha256: entry.sha256,
                filter,
            },
            weight,
            None,
        );
    }
    dir_batch.finish();
    HAS_ENTRIES.store(true, Ordering::Relaxed);
}

/// Look up a cached raw line count for `(path, stamp)` without opening `path`.
#[must_use]
pub fn known_line_count(
    path: &Path,
    stamp: SourceStamp,
    store: Option<&dyn IndexPersistence>,
) -> Option<usize> {
    if let Some(store) = store
        && let Some(parent) = path.parent()
    {
        store.ensure_directory_loaded(parent);
    }
    if !HAS_ENTRIES.load(Ordering::Relaxed) {
        return None;
    }
    with_path_key(path, |key| {
        let hit = TRIGRAMS.get(key)?;
        (hit.value.stamp == stamp)
            .then_some(hit.value.line_count)
            .flatten()
            .map(|n| n as usize)
    })
    .flatten()
}

/// Record a settled, regular file's bytes in [`TRIGRAMS`] when eligible.
pub fn record_bytes(path: &Path, settled: SourceStamp, bytes: &[u8], sha256: Option<[u8; 32]>) {
    record_bytes_with(path, settled, bytes, sha256, None);
}

pub fn record_bytes_with(
    path: &Path,
    settled: SourceStamp,
    bytes: &[u8],
    sha256: Option<[u8; 32]>,
    store: Option<&dyn IndexPersistence>,
) {
    if bytes.len() as u64 != settled.size {
        return;
    }
    record_bytes_inner(
        path,
        settled,
        bytes,
        sha256,
        None,
        None,
        Some(count_raw_lines(bytes)),
        store,
    );
}

/// Record a settled, regular file proven clean by [`crate::types::SourceJudge`] (`masked == 0`).
#[cfg(test)]
pub(crate) fn record_clean_judged(path: &Path, settled: SourceStamp, bytes: &[u8]) {
    record_clean_judged_with(path, settled, &crate::digest::LazyDigest::new(bytes), None);
}

/// Record the bytes of `read`, a settled, regular file proven clean, with
/// their digest: the one the judge of the read took, else hashed now.
pub(crate) fn record_clean_judged_with(
    path: &Path,
    settled: SourceStamp,
    read: &crate::digest::LazyDigest<'_>,
    store: Option<&dyn IndexPersistence>,
) {
    let bytes = read.bytes();
    if bytes.len() as u64 != settled.size {
        return;
    }
    record_bytes_inner(
        path,
        settled,
        bytes,
        None,
        Some(read),
        Some(0),
        Some(count_raw_lines(bytes)),
        store,
    );
}

/// Record a settled, regular file whose redacted `served_bytes` were judged
/// whole with `masked_spans` redacted spans (`raw_line_count` from raw bytes).
/// Only redacted `served_bytes` are indexed — never raw secret bytes.
pub(crate) fn record_served_judged_with(
    path: &Path,
    settled: SourceStamp,
    served_bytes: &[u8],
    masked_spans: u32,
    raw_line_count: Option<u32>,
    store: Option<&dyn IndexPersistence>,
) {
    record_bytes_inner(
        path,
        settled,
        served_bytes,
        None,
        None,
        Some(masked_spans),
        raw_line_count,
        store,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal indexing entry carries stamp, digest, and trigram state"
)]
fn record_bytes_inner(
    path: &Path,
    settled: SourceStamp,
    bytes: &[u8],
    sha256: Option<[u8; 32]>,
    hash_when_absent: Option<&crate::digest::LazyDigest<'_>>,
    judged_masked: Option<u32>,
    line_count: Option<u32>,
    store: Option<&dyn IndexPersistence>,
) {
    if bytes.len() > MAX_INDEXED_FILE_BYTES
        || has_utf16_bom(bytes)
        || memchr::memchr(0, bytes).is_some()
        || sniff(bytes) != BinaryVerdict::Text
    {
        return;
    }
    let Some((existing_keep, existing_judged, merged_lines, mut merged_sha)) =
        with_path_key(path, |key| {
            if let Some(hit) = TRIGRAMS.get(key)
                && hit.value.stamp == settled
            {
                let need_sha = sha256.is_some() || hash_when_absent.is_some();
                let has_sha = !need_sha || hit.value.sha256.is_some();
                let has_judged = judged_masked.is_none() || hit.value.judged_masked.is_some();
                let has_lines = line_count.is_none() || hit.value.line_count.is_some();
                return (
                    has_sha && has_judged && has_lines,
                    hit.value.judged_masked,
                    line_count.or(hit.value.line_count),
                    sha256.or(hit.value.sha256),
                );
            }
            (false, None, line_count, sha256)
        })
    else {
        return;
    };
    if existing_keep {
        return;
    }
    // The bytes this record holds are judged when its caller judged them or
    // the store finds a read shows them as they are. Bytes no judge has read
    // never replace a judged entry of the same version (its filter is of the
    // text the judge served), and only judged bytes are kept on disk.
    let judged_masked = match (judged_masked, existing_judged) {
        (Some(masked), _) => Some(masked),
        // A judge cleared these very bytes (this version, as they are).
        (None, Some(0)) => Some(0),
        (None, Some(_)) => return,
        (None, None) => store
            .filter(|store| store.serves_unchanged(path, bytes))
            .map(|_| 0),
    };
    let merged_masked = judged_masked;
    if merged_sha.is_none()
        && let Some(read) = hash_when_absent
    {
        merged_sha = Some(read.get());
    }
    let filter = build_filter(bytes);
    let ascii_only = bytes.is_ascii();
    if let Some(store) = store
        && merged_masked.is_some()
        && let Some(file_name) = path.file_name().and_then(|n| n.to_str())
    {
        store.record_file(
            path,
            PersistedFileIndex {
                file_name: file_name.to_owned(),
                stamp: settled,
                ascii_only,
                judged_masked: merged_masked,
                line_count: merged_lines,
                sha256: merged_sha,
                filter: PersistedFilter::from(&filter),
            },
        );
    }
    dir_summary::evict_parent(path);
    let key = path.to_string_lossy().into_owned();
    let weight = key
        .len()
        .saturating_add(size_of::<StampedTrigrams>())
        .saturating_add(filter.weight_bytes());
    let _ = TRIGRAMS.insert(
        key,
        StampedTrigrams {
            stamp: settled,
            ascii_only,
            judged_masked: merged_masked,
            line_count: merged_lines,
            sha256: merged_sha,
            filter,
        },
        weight,
        None,
    );
    HAS_ENTRIES.store(true, Ordering::Relaxed);
}

impl StampedTrigrams {
    fn admits(&self, query: &TrigramQuery) -> bool {
        for clause in &query.clauses {
            let alts = if !query.fold_unicode || self.ascii_only {
                Some(&clause.ascii_alts)
            } else {
                clause.unicode_safe_alts.as_ref()
            };
            let Some(alts) = alts else {
                continue;
            };
            let clause_hit = alts
                .iter()
                .any(|alt| alt.iter().all(|tri| self.filter.may_contain(*tri)));
            if !clause_hit {
                return false;
            }
        }
        true
    }
}

impl TrigramQuery {
    /// Build a [`TrigramQuery`] for a `localSearch` walk when sound.
    #[must_use]
    pub(crate) fn for_text_search(
        opts: &TextSearchOptions,
        spelled: &str,
        judge_gated: bool,
        pattern_avoids_written: bool,
    ) -> Option<Self> {
        let requires_clean_judged = opts.count_masked;
        if opts.invert_match.unwrap_or(false)
            || opts.output == SearchOutput::FilesWithoutMatch
            || opts.syntax == PatternSyntax::Pcre2
            || (!requires_clean_judged && opts.judge.is_some() && !judge_gated)
            || (requires_clean_judged && !pattern_avoids_written)
        {
            return None;
        }
        let fold_default = opts.case != CaseRule::Sensitive;
        let mut clauses = Vec::new();
        let mut fold_unicode = fold_default;

        if opts.syntax == PatternSyntax::Literal {
            if let Some(clause) =
                build_clause(std::iter::once(opts.pattern.as_bytes()), fold_unicode)
            {
                clauses.push(clause);
            }
        } else if let Some((clause, had_caseless_group)) =
            extract_regex_clause(opts, spelled, fold_default)
        {
            fold_unicode |= had_caseless_group;
            clauses.push(clause);
        }

        if opts.judge.is_none()
            && let Some(required_terms) = &opts.file_contains_all
        {
            for term in required_terms {
                if let Some(clause) = build_clause(std::iter::once(term.as_bytes()), fold_unicode) {
                    clauses.push(clause);
                }
            }
        }

        (!clauses.is_empty()).then(|| Self {
            query_id: NEXT_QUERY_ID.fetch_add(1, Ordering::Relaxed),
            fold_unicode,
            requires_clean_judged,
            clauses: clauses.into_boxed_slice(),
        })
    }

    /// Build a case-sensitive [`TrigramQuery`] from CNF literal groups
    /// (`AnchorFilter` in `astSearch`).
    #[must_use]
    pub fn for_anchor_groups(groups: &[&[String]]) -> Option<Self> {
        let mut clauses = Vec::new();
        for group in groups {
            if group.is_empty() || group.iter().any(String::is_empty) {
                continue;
            }
            if let Some(clause) = build_clause(group.iter().map(String::as_bytes), false) {
                clauses.push(clause);
            }
        }
        (!clauses.is_empty()).then(|| Self {
            query_id: NEXT_QUERY_ID.fetch_add(1, Ordering::Relaxed),
            fold_unicode: false,
            requires_clean_judged: false,
            clauses: clauses.into_boxed_slice(),
        })
    }

    /// True when [`TRIGRAMS`] holds an entry for `(path, stamp)` that proves
    /// no match of `self` can occur in the file.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn proven_absent(&self, path: &Path, stamp: SourceStamp) -> bool {
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return false;
        }
        with_path_key(path, |key| {
            TRIGRAMS.get(key).is_some_and(|hit| {
                hit.value.stamp == stamp
                    && (!self.requires_clean_judged || hit.value.judged_masked.is_some())
                    && !hit.value.admits(self)
            })
        })
        .unwrap_or(false)
    }

    /// Probes [`TRIGRAMS`] in memory first (hydrating from `store` on cold
    /// directory miss when provided); only when an indexed entry rejects
    /// `self` does it verify `path`'s current [`SourceStamp`], returning
    /// `(file_len, verified_stamp, masked_spans)`.
    #[must_use]
    pub(crate) fn proven_absent_stat_or_known(
        &self,
        path: &Path,
        known_stamp: Option<SourceStamp>,
        store: Option<&dyn IndexPersistence>,
    ) -> Option<(u64, SourceStamp, u32)> {
        if let Some(store) = store
            && let Some(parent) = path.parent()
        {
            dir_summary::ensure_dir_loaded_once(self.query_id, parent, store);
        }
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return None;
        }
        let (expected_stamp, masked) = match dir_summary::proven_absent_in_dir(self, path) {
            Some(found) => found,
            None => with_path_key(path, |key| {
                let hit = TRIGRAMS.get(key)?;
                if self.requires_clean_judged && hit.value.judged_masked.is_none() {
                    return None;
                }
                (!hit.value.admits(self))
                    .then_some((hit.value.stamp, hit.value.judged_masked.unwrap_or(0)))
            })??,
        };
        if let Some(current) = known_stamp {
            return (current == expected_stamp).then_some((current.size, current, masked));
        }
        let meta = std::fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        let current = SourceStamp::of(&meta)?;
        (current == expected_stamp).then_some((meta.len(), current, masked))
    }

    /// When [`TRIGRAMS`] holds an entry with cached SHA-256 for `(path, stamp)`
    /// that proves `self` absent, returns its lowercase hex digest, hydrating
    /// `path`'s parent directory pack from `store` first when provided.
    #[must_use]
    pub fn proven_absent_digest_with(
        &self,
        path: &Path,
        stamp: SourceStamp,
        store: Option<&dyn IndexPersistence>,
    ) -> Option<String> {
        if let Some(store) = store
            && let Some(parent) = path.parent()
        {
            store.ensure_directory_loaded(parent);
        }
        self.proven_absent_digest(path, stamp)
    }

    /// When [`TRIGRAMS`] holds an entry with cached SHA-256 for `(path, stamp)`
    /// that proves `self` absent, returns its lowercase hex digest.
    #[must_use]
    pub fn proven_absent_digest(&self, path: &Path, stamp: SourceStamp) -> Option<String> {
        if !HAS_ENTRIES.load(Ordering::Relaxed) {
            return None;
        }
        // Only a filter of the raw bytes speaks for them: one of the text a
        // judge served (masked spans) lacks what it replaced.
        let bytes = with_path_key(path, |key| {
            let hit = TRIGRAMS.get(key)?;
            (hit.value.stamp == stamp
                && hit.value.judged_masked.is_none_or(|masked| masked == 0)
                && !hit.value.admits(self))
            .then_some(hit.value.sha256)
            .flatten()
        })??;
        Some(hex_lower(&bytes))
    }
}

pub fn hex_lower(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn extract_regex_clause(
    opts: &TextSearchOptions,
    spelled: &str,
    fold_default: bool,
) -> Option<(Clause, bool)> {
    let multiline = opts.multiline.unwrap_or(false);
    let mut ast = regex_syntax::ast::parse::Parser::new()
        .parse(spelled)
        .ok()?;
    let caseless_groups = strip_case_flags(&mut ast);
    let fold = fold_default || caseless_groups;
    let hir = regex_syntax::hir::translate::TranslatorBuilder::new()
        .multi_line(true)
        .dot_matches_new_line(multiline && opts.multiline_dotall.unwrap_or(false))
        .utf8(false)
        .build()
        .translate(spelled, &ast)
        .ok()?;
    let mut extractor = Extractor::new();
    let prefix = extractor.kind(ExtractKind::Prefix).extract(&hir);
    if let Some(lits) = prefix.literals()
        && let Some(clause) = build_clause_from_hir_lits(lits, fold)
    {
        return Some((clause, caseless_groups));
    }
    let suffix = extractor.kind(ExtractKind::Suffix).extract(&hir);
    let lits = suffix.literals()?;
    let clause = build_clause_from_hir_lits(lits, fold)?;
    Some((clause, caseless_groups))
}

fn build_clause_from_hir_lits(
    lits: &[regex_syntax::hir::literal::Literal],
    fold_unicode: bool,
) -> Option<Clause> {
    if lits.is_empty() || lits.len() > MAX_CLAUSE_ALTERNATIVES {
        return None;
    }
    let mut trimmed = Vec::with_capacity(lits.len());
    for lit in lits {
        let bytes = lit.as_bytes();
        let valid = match std::str::from_utf8(bytes) {
            Ok(s) => s.as_bytes(),
            Err(err) => &bytes[..err.valid_up_to()],
        };
        if valid.len() < 3 {
            return None;
        }
        trimmed.push(valid);
    }
    build_clause(trimmed, fold_unicode)
}

fn strip_case_flags(ast: &mut regex_syntax::ast::Ast) -> bool {
    use regex_syntax::ast::{Ast, Flag, Flags, FlagsItemKind, GroupKind};
    fn drop_case(flags: &mut Flags) -> bool {
        let before = flags.items.len();
        flags
            .items
            .retain(|item| item.kind != FlagsItemKind::Flag(Flag::CaseInsensitive));
        if flags
            .items
            .last()
            .is_some_and(|item| item.kind == FlagsItemKind::Negation)
        {
            flags.items.pop();
        }
        flags.items.len() != before
    }
    match ast {
        Ast::Flags(set) => drop_case(&mut set.flags),
        Ast::Group(group) => {
            let flagged = match &mut group.kind {
                GroupKind::NonCapturing(flags) => drop_case(flags),
                GroupKind::CaptureIndex(_) | GroupKind::CaptureName { .. } => false,
            };
            strip_case_flags(&mut group.ast) | flagged
        }
        Ast::Repetition(rep) => strip_case_flags(&mut rep.ast),
        Ast::Alternation(alt) => alt
            .asts
            .iter_mut()
            .fold(false, |acc, sub| strip_case_flags(sub) | acc),
        Ast::Concat(cat) => cat
            .asts
            .iter_mut()
            .fold(false, |acc, sub| strip_case_flags(sub) | acc),
        Ast::Empty(_)
        | Ast::Literal(_)
        | Ast::Dot(_)
        | Ast::Assertion(_)
        | Ast::ClassUnicode(_)
        | Ast::ClassPerl(_)
        | Ast::ClassBracketed(_) => false,
    }
}

/// Remove any cached trigram entry for `path`.
pub fn evict_path(path: &Path) {
    dir_summary::evict_parent(path);
    let _ = with_path_key(path, |key| TRIGRAMS.remove(key));
}

#[cfg(test)]
mod tests;
