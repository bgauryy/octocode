//! Source-free `zerocopy` packfile codec and persistence types for subtree
//! trigram and judgment metadata (`cache/local-index`).
//!
//! Each `.pack` file stores directory paths, per-file `SourceStamp`s, metadata
//! flags (`ascii_only`, `judged_masked`, `line_count`, `sha256`), and aligned
//! case-folded trigram filters (`Sorted`, `Bloom1K`, `Bloom4K`, `Bloom16K`)
//! verified end-to-end with `crc32fast` — never raw source text or secret spans.

use std::path::PathBuf;

use crc32fast::Hasher as Crc32Hasher;
use zerocopy::byteorder::little_endian::{U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned};

use crate::stamp::SourceStamp;
pub use crate::types::{IndexPersistence, PersistedFileIndex, PersistedFilter};

use super::Filter;

/// Eight-byte packfile magic and format version (`v4`). `v4` packs name no
/// path a reply shows redacted and hold no filter of text a read redacts
/// (the store holds such entries in memory); an older pack fails
/// [`PackView::parse`] and is discarded, never merged.
pub const PACK_MAGIC: [u8; 8] = *b"OCPK\x04\x00\x00\x00";

const FLAG_ASCII_ONLY: u8 = 0x01;
const FLAG_HAS_JUDGED_MASKED: u8 = 0x02;
const FLAG_HAS_LINE_COUNT: u8 = 0x04;
const FLAG_HAS_SHA256: u8 = 0x08;
const KNOWN_FLAGS: u8 =
    FLAG_ASCII_ONLY | FLAG_HAS_JUDGED_MASKED | FLAG_HAS_LINE_COUNT | FLAG_HAS_SHA256;

const FILTER_KIND_SORTED: u8 = 0;
const FILTER_KIND_BLOOM_1K: u8 = 1;
const FILTER_KIND_BLOOM_4K: u8 = 2;
const FILTER_KIND_BLOOM_16K: u8 = 3;

/// Fixed 48-byte packfile header at offset `0`.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct PackHeader {
    pub magic: [u8; 8],
    pub payload_crc32: U32,
    pub version_flags: U32,
    pub dir_count: U32,
    pub entry_count: U32,
    pub dirs_offset: U32,
    pub entries_offset: U32,
    pub filters_offset: U32,
    pub filters_len: U32,
    pub strings_offset: U32,
    pub strings_len: U32,
}

/// Eight-byte directory record referencing a UTF-8 directory path in `strings`.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct PackDirRecord {
    pub path_offset: U32,
    pub path_len: U32,
}

/// Fixed 96-byte file metadata record referencing `dirs`, `filters`, and `strings`.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct PackEntryRecord {
    pub size: U64,
    pub modified_ns: U64,
    pub changed_ns: U64,
    pub inode: U64,
    pub dir_index: U32,
    pub name_offset: U32,
    pub name_len: U32,
    pub judged_masked: U32,
    pub line_count: U32,
    pub filter_offset: U32,
    pub filter_len: U32,
    pub flags: u8,
    pub filter_kind: u8,
    pub reserved: [u8; 2],
    pub sha256: [u8; 32],
}

const _: () = assert!(size_of::<PackHeader>() == 48);
const _: () = assert!(size_of::<PackDirRecord>() == 8);
const _: () = assert!(size_of::<PackEntryRecord>() == 96);

/// Persisted file entries belonging to one canonical directory inside a subtree pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtreeDirEntries {
    pub dir: PathBuf,
    pub entries: Vec<PersistedFileIndex>,
}

/// Validated zero-copy view over an encoded `.pack` buffer.
#[derive(Clone, Copy, Debug)]
pub struct PackView<'a> {
    header: &'a PackHeader,
    dirs: &'a [PackDirRecord],
    entries: &'a [PackEntryRecord],
    filters: &'a [u8],
    strings: &'a str,
}

impl<'a> PackView<'a> {
    /// Validate magic, version, `crc32fast` checksum, section bounds, and cast
    /// directory and entry tables zero-copy without heap allocation.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let (header, payload) = PackHeader::ref_from_prefix(bytes).ok()?;
        if header.magic != PACK_MAGIC || header.version_flags.get() != 0 {
            return None;
        }
        let mut crc = Crc32Hasher::new();
        crc.update(payload);
        if crc.finalize() != header.payload_crc32.get() {
            return None;
        }

        let dir_count = usize::try_from(header.dir_count.get()).ok()?;
        let entry_count = usize::try_from(header.entry_count.get()).ok()?;
        let dirs_offset = usize::try_from(header.dirs_offset.get()).ok()?;
        let entries_offset = usize::try_from(header.entries_offset.get()).ok()?;
        let filters_offset = usize::try_from(header.filters_offset.get()).ok()?;
        let filters_len = usize::try_from(header.filters_len.get()).ok()?;
        let strings_offset = usize::try_from(header.strings_offset.get()).ok()?;
        let strings_len = usize::try_from(header.strings_len.get()).ok()?;

        if dirs_offset != size_of::<PackHeader>() || !filters_len.is_multiple_of(8) {
            return None;
        }
        let dirs_bytes = dir_count.checked_mul(size_of::<PackDirRecord>())?;
        let dirs_end = dirs_offset.checked_add(dirs_bytes)?;
        if entries_offset != dirs_end {
            return None;
        }
        let entries_bytes = entry_count.checked_mul(size_of::<PackEntryRecord>())?;
        let entries_end = entries_offset.checked_add(entries_bytes)?;
        if filters_offset != entries_end {
            return None;
        }
        let filters_end = filters_offset.checked_add(filters_len)?;
        if strings_offset != filters_end {
            return None;
        }
        let strings_end = strings_offset.checked_add(strings_len)?;
        if strings_end != bytes.len() {
            return None;
        }

        let dirs = <[PackDirRecord]>::ref_from_bytes(bytes.get(dirs_offset..dirs_end)?).ok()?;
        let entries =
            <[PackEntryRecord]>::ref_from_bytes(bytes.get(entries_offset..entries_end)?).ok()?;
        let filters = bytes.get(filters_offset..filters_end)?;
        let strings_bytes = bytes.get(strings_offset..strings_end)?;
        // Validate the entire contiguous UTF-8 string slab once in a single
        // SIMD pass; per-record lookups then need only O(1) bounds/boundary
        // slicing (`str::get`) with zero repeated `simdutf8` scans.
        let strings = simdutf8::basic::from_utf8(strings_bytes).ok()?;

        for dir in dirs {
            let _ = slice_validated_str(strings, dir.path_offset.get(), dir.path_len.get())?;
        }
        for entry in entries {
            let dir_idx = usize::try_from(entry.dir_index.get()).ok()?;
            if dir_idx >= dirs.len() {
                return None;
            }
            if (entry.flags & !KNOWN_FLAGS) != 0 || entry.reserved != [0, 0] {
                return None;
            }
            let _ = slice_validated_str(strings, entry.name_offset.get(), entry.name_len.get())?;
            validate_filter_bounds(
                filters,
                entry.filter_kind,
                entry.filter_offset.get(),
                entry.filter_len.get(),
            )?;
        }

        Some(Self {
            header,
            dirs,
            entries,
            filters,
            strings,
        })
    }

    #[must_use]
    pub const fn header(&self) -> &'a PackHeader {
        self.header
    }

    #[must_use]
    pub const fn dirs(&self) -> &'a [PackDirRecord] {
        self.dirs
    }

    #[must_use]
    pub const fn entries(&self) -> &'a [PackEntryRecord] {
        self.entries
    }

    #[must_use]
    pub fn dir_path(&self, index: u32) -> Option<&'a str> {
        let idx = usize::try_from(index).ok()?;
        let rec = self.dirs.get(idx)?;
        slice_validated_str(self.strings, rec.path_offset.get(), rec.path_len.get())
    }

    #[must_use]
    pub fn entry_name(&self, entry: &PackEntryRecord) -> Option<&'a str> {
        slice_validated_str(self.strings, entry.name_offset.get(), entry.name_len.get())
    }

    #[must_use]
    pub fn materialize_persisted_entry(&self, rec: &PackEntryRecord) -> Option<PersistedFileIndex> {
        let file_name = self.entry_name(rec)?.to_owned();
        let filter = persisted_filter_from_record(
            self.filters,
            rec.filter_kind,
            rec.filter_offset.get(),
            rec.filter_len.get(),
        )?;
        Some(PersistedFileIndex {
            file_name,
            stamp: stamp_of_record(rec),
            ascii_only: (rec.flags & FLAG_ASCII_ONLY) != 0,
            judged_masked: ((rec.flags & FLAG_HAS_JUDGED_MASKED) != 0)
                .then(|| rec.judged_masked.get()),
            line_count: ((rec.flags & FLAG_HAS_LINE_COUNT) != 0).then(|| rec.line_count.get()),
            sha256: ((rec.flags & FLAG_HAS_SHA256) != 0).then_some(rec.sha256),
            filter,
        })
    }

    pub(super) fn runtime_filter(&self, rec: &PackEntryRecord) -> Option<Filter> {
        runtime_filter_from_record(
            self.filters,
            rec.filter_kind,
            rec.filter_offset.get(),
            rec.filter_len.get(),
        )
    }
}

pub(super) const fn stamp_of_record(rec: &PackEntryRecord) -> SourceStamp {
    SourceStamp {
        size: rec.size.get(),
        modified_ns: rec.modified_ns.get(),
        changed_ns: rec.changed_ns.get(),
        inode: rec.inode.get(),
    }
}

pub(super) const fn record_ascii_only(rec: &PackEntryRecord) -> bool {
    (rec.flags & FLAG_ASCII_ONLY) != 0
}

pub(super) fn record_judged_masked(rec: &PackEntryRecord) -> Option<u32> {
    ((rec.flags & FLAG_HAS_JUDGED_MASKED) != 0).then(|| rec.judged_masked.get())
}

pub(super) fn record_line_count(rec: &PackEntryRecord) -> Option<u32> {
    ((rec.flags & FLAG_HAS_LINE_COUNT) != 0).then(|| rec.line_count.get())
}

pub(super) const fn record_sha256(rec: &PackEntryRecord) -> Option<[u8; 32]> {
    if (rec.flags & FLAG_HAS_SHA256) != 0 {
        Some(rec.sha256)
    } else {
        None
    }
}

fn slice_validated_str(strings: &str, offset: u32, len: u32) -> Option<&str> {
    let start = offset as usize;
    let end = start.checked_add(len as usize)?;
    strings.get(start..end)
}

fn validate_filter_bounds(
    filters: &[u8],
    kind: u8,
    offset: u32,
    elem_len: u32,
) -> Option<(usize, usize)> {
    let start = usize::try_from(offset).ok()?;
    if !start.is_multiple_of(8) {
        return None;
    }
    let elems = usize::try_from(elem_len).ok()?;
    let byte_len = match kind {
        FILTER_KIND_SORTED => elems.checked_mul(size_of::<U32>())?,
        FILTER_KIND_BLOOM_1K if elems == 128 => 128 * size_of::<U64>(),
        FILTER_KIND_BLOOM_4K if elems == 512 => 512 * size_of::<U64>(),
        FILTER_KIND_BLOOM_16K if elems == 2048 => 2048 * size_of::<U64>(),
        _ => return None,
    };
    let end = start.checked_add(byte_len)?;
    (end <= filters.len()).then_some((start, end))
}

fn decode_bloom_box<const N: usize>(slice: &[u8]) -> Option<Box<[u64; N]>> {
    let words = <[U64; N]>::ref_from_bytes(slice).ok()?;
    let mut out = vec![0u64; N];
    for (dst, src) in out.iter_mut().zip(words.iter()) {
        *dst = src.get();
    }
    out.into_boxed_slice().try_into().ok()
}

fn decode_sorted_box(slice: &[u8]) -> Option<Box<[u32]>> {
    let words = <[U32]>::ref_from_bytes(slice).ok()?;
    let mut out = Vec::with_capacity(words.len());
    for word in words {
        out.push(word.get());
    }
    Some(out.into_boxed_slice())
}

fn persisted_filter_from_record(
    filters: &[u8],
    kind: u8,
    offset: u32,
    elem_len: u32,
) -> Option<PersistedFilter> {
    let (start, end) = validate_filter_bounds(filters, kind, offset, elem_len)?;
    let slice = filters.get(start..end)?;
    match kind {
        FILTER_KIND_SORTED => Some(PersistedFilter::Sorted(decode_sorted_box(slice)?)),
        FILTER_KIND_BLOOM_1K => Some(PersistedFilter::Bloom1K(decode_bloom_box::<128>(slice)?)),
        FILTER_KIND_BLOOM_4K => Some(PersistedFilter::Bloom4K(decode_bloom_box::<512>(slice)?)),
        FILTER_KIND_BLOOM_16K => Some(PersistedFilter::Bloom16K(decode_bloom_box::<2048>(slice)?)),
        _ => None,
    }
}

fn runtime_filter_from_record(
    filters: &[u8],
    kind: u8,
    offset: u32,
    elem_len: u32,
) -> Option<Filter> {
    let start = offset as usize;
    let byte_len = match kind {
        FILTER_KIND_SORTED => (elem_len as usize).checked_mul(size_of::<U32>())?,
        FILTER_KIND_BLOOM_1K => 128 * size_of::<U64>(),
        FILTER_KIND_BLOOM_4K => 512 * size_of::<U64>(),
        FILTER_KIND_BLOOM_16K => 2048 * size_of::<U64>(),
        _ => return None,
    };
    let slice = filters.get(start..start.checked_add(byte_len)?)?;
    match kind {
        FILTER_KIND_SORTED => Some(Filter::Sorted(decode_sorted_box(slice)?)),
        FILTER_KIND_BLOOM_1K => Some(Filter::Bloom1K(decode_bloom_box::<128>(slice)?)),
        FILTER_KIND_BLOOM_4K => Some(Filter::Bloom4K(decode_bloom_box::<512>(slice)?)),
        FILTER_KIND_BLOOM_16K => Some(Filter::Bloom16K(decode_bloom_box::<2048>(slice)?)),
        _ => None,
    }
}

impl From<&Filter> for PersistedFilter {
    fn from(filter: &Filter) -> Self {
        match filter {
            Filter::Sorted(v) => Self::Sorted(v.clone()),
            Filter::Bloom1K(v) => Self::Bloom1K(v.clone()),
            Filter::Bloom4K(v) => Self::Bloom4K(v.clone()),
            Filter::Bloom16K(v) => Self::Bloom16K(v.clone()),
        }
    }
}

impl From<PersistedFilter> for Filter {
    fn from(filter: PersistedFilter) -> Self {
        match filter {
            PersistedFilter::Sorted(v) => Self::Sorted(v),
            PersistedFilter::Bloom1K(v) => Self::Bloom1K(v),
            PersistedFilter::Bloom4K(v) => Self::Bloom4K(v),
            PersistedFilter::Bloom16K(v) => Self::Bloom16K(v),
        }
    }
}

fn push_string(strings: &mut Vec<u8>, value: &str) -> Option<(U32, U32)> {
    let offset = u32::try_from(strings.len()).ok()?;
    let len = u32::try_from(value.len()).ok()?;
    let _ = offset.checked_add(len)?;
    strings.extend_from_slice(value.as_bytes());
    Some((U32::new(offset), U32::new(len)))
}

fn push_filter(filters: &mut Vec<u8>, filter: &PersistedFilter) -> Option<(u8, U32, U32)> {
    while !filters.len().is_multiple_of(8) {
        filters.push(0);
    }
    let offset = u32::try_from(filters.len()).ok()?;
    let (kind, elem_len) = match filter {
        PersistedFilter::Sorted(words) => {
            let count = u32::try_from(words.len()).ok()?;
            let byte_len = words.len().checked_mul(size_of::<U32>())?;
            let _ = offset.checked_add(u32::try_from(byte_len).ok()?)?;
            filters.reserve(byte_len + 4);
            for &word in words.iter() {
                filters.extend_from_slice(U32::new(word).as_bytes());
            }
            (FILTER_KIND_SORTED, count)
        }
        PersistedFilter::Bloom1K(words) => {
            filters.reserve(128 * size_of::<U64>());
            for &word in words.iter() {
                filters.extend_from_slice(U64::new(word).as_bytes());
            }
            (FILTER_KIND_BLOOM_1K, 128)
        }
        PersistedFilter::Bloom4K(words) => {
            filters.reserve(512 * size_of::<U64>());
            for &word in words.iter() {
                filters.extend_from_slice(U64::new(word).as_bytes());
            }
            (FILTER_KIND_BLOOM_4K, 512)
        }
        PersistedFilter::Bloom16K(words) => {
            filters.reserve(2048 * size_of::<U64>());
            for &word in words.iter() {
                filters.extend_from_slice(U64::new(word).as_bytes());
            }
            (FILTER_KIND_BLOOM_16K, 2048)
        }
    };
    while !filters.len().is_multiple_of(8) {
        filters.push(0);
    }
    Some((kind, U32::new(offset), U32::new(elem_len)))
}

/// Encode directory groups of one workspace subtree bucket into a `zerocopy`
/// aligned, `crc32fast`-verified `.pack` image.
#[must_use]
pub fn encode_subtree_pack(dirs: &[SubtreeDirEntries]) -> Option<Vec<u8>> {
    let total_entries: usize = dirs.iter().map(|d| d.entries.len()).sum();
    let mut dir_records = Vec::with_capacity(dirs.len());
    let mut entry_records = Vec::with_capacity(total_entries);
    let mut filters = Vec::with_capacity(total_entries.saturating_mul(64));
    let mut strings = Vec::with_capacity(dirs.len().saturating_mul(48) + total_entries * 24);

    for group in dirs {
        if group.entries.is_empty() {
            continue;
        }
        let Some(dir_str) = group.dir.to_str() else {
            continue;
        };
        let dir_index = u32::try_from(dir_records.len()).ok()?;
        let (path_offset, path_len) = push_string(&mut strings, dir_str)?;
        dir_records.push(PackDirRecord {
            path_offset,
            path_len,
        });

        for entry in &group.entries {
            let (name_offset, name_len) = push_string(&mut strings, &entry.file_name)?;
            let (filter_kind, filter_offset, filter_len) =
                push_filter(&mut filters, &entry.filter)?;
            let mut flags = 0u8;
            if entry.ascii_only {
                flags |= FLAG_ASCII_ONLY;
            }
            if entry.judged_masked.is_some() {
                flags |= FLAG_HAS_JUDGED_MASKED;
            }
            if entry.line_count.is_some() {
                flags |= FLAG_HAS_LINE_COUNT;
            }
            if entry.sha256.is_some() {
                flags |= FLAG_HAS_SHA256;
            }
            entry_records.push(PackEntryRecord {
                size: U64::new(entry.stamp.size),
                modified_ns: U64::new(entry.stamp.modified_ns),
                changed_ns: U64::new(entry.stamp.changed_ns),
                inode: U64::new(entry.stamp.inode),
                dir_index: U32::new(dir_index),
                name_offset,
                name_len,
                judged_masked: U32::new(entry.judged_masked.unwrap_or(0)),
                line_count: U32::new(entry.line_count.unwrap_or(0)),
                filter_offset,
                filter_len,
                flags,
                filter_kind,
                reserved: [0, 0],
                sha256: entry.sha256.unwrap_or([0u8; 32]),
            });
        }
    }

    let dirs_offset = u32::try_from(size_of::<PackHeader>()).ok()?;
    let dirs_bytes =
        u32::try_from(dir_records.len().checked_mul(size_of::<PackDirRecord>())?).ok()?;
    let entries_offset = dirs_offset.checked_add(dirs_bytes)?;
    let entries_bytes = u32::try_from(
        entry_records
            .len()
            .checked_mul(size_of::<PackEntryRecord>())?,
    )
    .ok()?;
    let filters_offset = entries_offset.checked_add(entries_bytes)?;
    let filters_len = u32::try_from(filters.len()).ok()?;
    let strings_offset = filters_offset.checked_add(filters_len)?;
    let strings_len = u32::try_from(strings.len()).ok()?;
    let total_len = usize::try_from(strings_offset.checked_add(strings_len)?).ok()?;

    let mut out = Vec::with_capacity(total_len);
    let placeholder = PackHeader {
        magic: PACK_MAGIC,
        payload_crc32: U32::new(0),
        version_flags: U32::new(0),
        dir_count: U32::new(u32::try_from(dir_records.len()).ok()?),
        entry_count: U32::new(u32::try_from(entry_records.len()).ok()?),
        dirs_offset: U32::new(dirs_offset),
        entries_offset: U32::new(entries_offset),
        filters_offset: U32::new(filters_offset),
        filters_len: U32::new(filters_len),
        strings_offset: U32::new(strings_offset),
        strings_len: U32::new(strings_len),
    };
    out.extend_from_slice(placeholder.as_bytes());
    out.extend_from_slice(dir_records.as_slice().as_bytes());
    out.extend_from_slice(entry_records.as_slice().as_bytes());
    out.extend_from_slice(&filters);
    out.extend_from_slice(&strings);

    let mut crc = Crc32Hasher::new();
    crc.update(out.get(size_of::<PackHeader>()..)?);
    let final_header = PackHeader {
        payload_crc32: U32::new(crc.finalize()),
        ..placeholder
    };
    out.get_mut(..size_of::<PackHeader>())?
        .copy_from_slice(final_header.as_bytes());
    Some(out)
}

/// Zero-clone incremental `.pack` merge: copies unchanged filter byte slices
/// directly from `existing` (without allocating or re-encoding `PersistedFilter`
/// boxes) and overlays `updates` on top in a single CRC32 pass.
#[must_use]
pub fn encode_merged_subtree_pack(
    existing: Option<&PackView<'_>>,
    updates: &std::collections::BTreeMap<
        PathBuf,
        std::collections::BTreeMap<String, PersistedFileIndex>,
    >,
) -> Option<Vec<u8>> {
    use std::collections::BTreeMap;

    let Some(view) = existing else {
        let groups: Vec<SubtreeDirEntries> = updates
            .iter()
            .filter(|(_, entries)| !entries.is_empty())
            .map(|(dir, entries)| SubtreeDirEntries {
                dir: dir.clone(),
                entries: entries.values().cloned().collect(),
            })
            .collect();
        return encode_subtree_pack(&groups);
    };

    enum MergedEntry<'a> {
        Existing(&'a PackEntryRecord),
        Updated {
            entry: &'a PersistedFileIndex,
            existing: Option<&'a PackEntryRecord>,
        },
    }

    let mut by_dir: BTreeMap<&str, BTreeMap<&str, MergedEntry<'_>>> = BTreeMap::new();
    for rec in view.entries() {
        let dir_str = view.dir_path(rec.dir_index.get())?;
        let name_str = view.entry_name(rec)?;
        by_dir
            .entry(dir_str)
            .or_default()
            .insert(name_str, MergedEntry::Existing(rec));
    }
    for (dir_path, entries) in updates {
        let Some(dir_str) = dir_path.to_str() else {
            continue;
        };
        let dir_map = by_dir.entry(dir_str).or_default();
        for (name, entry) in entries {
            let prev = match dir_map.get(name.as_str()) {
                Some(MergedEntry::Existing(rec)) => Some(*rec),
                _ => None,
            };
            dir_map.insert(
                name.as_str(),
                MergedEntry::Updated {
                    entry,
                    existing: prev,
                },
            );
        }
    }

    let total_entries: usize = by_dir.values().map(BTreeMap::len).sum();
    let mut dir_records = Vec::with_capacity(by_dir.len());
    let mut entry_records = Vec::with_capacity(total_entries);
    let mut filters = Vec::with_capacity(view.filters.len().saturating_add(updates.len() * 64));
    let mut strings = Vec::with_capacity(view.strings.len().saturating_add(updates.len() * 48));

    for (dir_str, entries) in by_dir {
        if entries.is_empty() {
            continue;
        }
        let dir_index = u32::try_from(dir_records.len()).ok()?;
        let (path_offset, path_len) = push_string(&mut strings, dir_str)?;
        dir_records.push(PackDirRecord {
            path_offset,
            path_len,
        });

        for (name_str, merged) in entries {
            let (name_offset, name_len) = push_string(&mut strings, name_str)?;
            match merged {
                MergedEntry::Existing(rec) => {
                    let (start, end) = validate_filter_bounds(
                        view.filters,
                        rec.filter_kind,
                        rec.filter_offset.get(),
                        rec.filter_len.get(),
                    )?;
                    while !filters.len().is_multiple_of(8) {
                        filters.push(0);
                    }
                    let filter_offset = u32::try_from(filters.len()).ok()?;
                    filters.extend_from_slice(view.filters.get(start..end)?);
                    while !filters.len().is_multiple_of(8) {
                        filters.push(0);
                    }
                    entry_records.push(PackEntryRecord {
                        dir_index: U32::new(dir_index),
                        name_offset,
                        name_len,
                        filter_offset: U32::new(filter_offset),
                        ..*rec
                    });
                }
                MergedEntry::Updated { entry, existing } => {
                    let same_stamp = existing.filter(|rec| stamp_of_record(rec) == entry.stamp);
                    let judged_masked = entry
                        .judged_masked
                        .or_else(|| same_stamp.and_then(record_judged_masked));
                    let line_count = entry
                        .line_count
                        .or_else(|| same_stamp.and_then(record_line_count));
                    let sha256 = entry.sha256.or_else(|| same_stamp.and_then(record_sha256));
                    let (filter_kind, filter_offset, filter_len) =
                        push_filter(&mut filters, &entry.filter)?;
                    let mut flags = 0u8;
                    if entry.ascii_only {
                        flags |= FLAG_ASCII_ONLY;
                    }
                    if judged_masked.is_some() {
                        flags |= FLAG_HAS_JUDGED_MASKED;
                    }
                    if line_count.is_some() {
                        flags |= FLAG_HAS_LINE_COUNT;
                    }
                    if sha256.is_some() {
                        flags |= FLAG_HAS_SHA256;
                    }
                    entry_records.push(PackEntryRecord {
                        size: U64::new(entry.stamp.size),
                        modified_ns: U64::new(entry.stamp.modified_ns),
                        changed_ns: U64::new(entry.stamp.changed_ns),
                        inode: U64::new(entry.stamp.inode),
                        dir_index: U32::new(dir_index),
                        name_offset,
                        name_len,
                        judged_masked: U32::new(judged_masked.unwrap_or(0)),
                        line_count: U32::new(line_count.unwrap_or(0)),
                        filter_offset,
                        filter_len,
                        flags,
                        filter_kind,
                        reserved: [0, 0],
                        sha256: sha256.unwrap_or([0u8; 32]),
                    });
                }
            }
        }
    }

    let dirs_offset = u32::try_from(size_of::<PackHeader>()).ok()?;
    let dirs_bytes =
        u32::try_from(dir_records.len().checked_mul(size_of::<PackDirRecord>())?).ok()?;
    let entries_offset = dirs_offset.checked_add(dirs_bytes)?;
    let entries_bytes = u32::try_from(
        entry_records
            .len()
            .checked_mul(size_of::<PackEntryRecord>())?,
    )
    .ok()?;
    let filters_offset = entries_offset.checked_add(entries_bytes)?;
    let filters_len = u32::try_from(filters.len()).ok()?;
    let strings_offset = filters_offset.checked_add(filters_len)?;
    let strings_len = u32::try_from(strings.len()).ok()?;
    let total_len = usize::try_from(strings_offset.checked_add(strings_len)?).ok()?;

    let mut out = Vec::with_capacity(total_len);
    let placeholder = PackHeader {
        magic: PACK_MAGIC,
        payload_crc32: U32::new(0),
        version_flags: U32::new(0),
        dir_count: U32::new(u32::try_from(dir_records.len()).ok()?),
        entry_count: U32::new(u32::try_from(entry_records.len()).ok()?),
        dirs_offset: U32::new(dirs_offset),
        entries_offset: U32::new(entries_offset),
        filters_offset: U32::new(filters_offset),
        filters_len: U32::new(filters_len),
        strings_offset: U32::new(strings_offset),
        strings_len: U32::new(strings_len),
    };
    out.extend_from_slice(placeholder.as_bytes());
    out.extend_from_slice(dir_records.as_slice().as_bytes());
    out.extend_from_slice(entry_records.as_slice().as_bytes());
    out.extend_from_slice(&filters);
    out.extend_from_slice(&strings);

    let mut crc = Crc32Hasher::new();
    crc.update(out.get(size_of::<PackHeader>()..)?);
    let final_header = PackHeader {
        payload_crc32: U32::new(crc.finalize()),
        ..placeholder
    };
    out.get_mut(..size_of::<PackHeader>())?
        .copy_from_slice(final_header.as_bytes());
    Some(out)
}

/// Decode a `.pack` image produced by [`encode_subtree_pack`]. Returns `None`
/// if magic, version, `crc32fast`, or any record bound is invalid.
#[must_use]
pub fn decode_subtree_pack(bytes: &[u8]) -> Option<Vec<SubtreeDirEntries>> {
    let view = PackView::parse(bytes)?;
    let mut dirs: Vec<SubtreeDirEntries> = Vec::with_capacity(view.dirs().len());
    for idx in 0..u32::try_from(view.dirs().len()).ok()? {
        let dir_str = view.dir_path(idx)?;
        dirs.push(SubtreeDirEntries {
            dir: PathBuf::from(dir_str),
            entries: Vec::new(),
        });
    }
    for rec in view.entries() {
        let dir_idx = usize::try_from(rec.dir_index.get()).ok()?;
        let item = view.materialize_persisted_entry(rec)?;
        dirs.get_mut(dir_idx)?.entries.push(item);
    }
    Some(dirs)
}

/// Encode `entries` of a single directory using the `v4` `.pack` format.
#[must_use]
pub fn encode_directory_shard(entries: &[PersistedFileIndex]) -> Vec<u8> {
    let group = SubtreeDirEntries {
        dir: PathBuf::from("."),
        entries: entries.to_vec(),
    };
    encode_subtree_pack(&[group]).unwrap_or_default()
}

/// Decode a single-directory shard produced by [`encode_directory_shard`].
#[must_use]
pub fn decode_directory_shard(bytes: &[u8]) -> Option<Vec<PersistedFileIndex>> {
    let mut groups = decode_subtree_pack(bytes)?;
    match groups.len() {
        0 => Some(Vec::new()),
        1 => Some(groups.remove(0).entries),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
