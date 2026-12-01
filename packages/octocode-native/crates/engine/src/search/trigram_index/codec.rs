//! Source-free binary codec and persistence trait for per-directory trigram
//! and judgment metadata shards (`cache/local-index-v1`).
//!
//! Stores only `SourceStamp`, flags (`ascii_only`, `judged_masked`,
//! `line_count`, `sha256`) and the case-folded trigram filter (`Sorted`,
//! `Bloom1K`, `Bloom4K`, `Bloom16K`) — never raw source text or secret spans.

use crate::stamp::SourceStamp;
pub use crate::types::{IndexPersistence, PersistedFileIndex, PersistedFilter};

use super::Filter;

const MAGIC: &[u8; 8] = b"OCLI\x01\x00\x00\x00";
const FLAG_ASCII_ONLY: u8 = 0x01;
const FLAG_HAS_JUDGED_MASKED: u8 = 0x02;
const FLAG_HAS_LINE_COUNT: u8 = 0x04;
const FLAG_HAS_SHA256: u8 = 0x08;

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

/// Encode `entries` of one directory into a compact binary shard.
#[must_use]
pub fn encode_directory_shard(entries: &[PersistedFileIndex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + entries.len() * 96);
    out.extend_from_slice(MAGIC);
    let count = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());

    for entry in entries.iter().take(count as usize) {
        let name_bytes = entry.file_name.as_bytes();
        let Ok(name_len) = u16::try_from(name_bytes.len()) else {
            continue;
        };
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&entry.stamp.size.to_le_bytes());
        out.extend_from_slice(&entry.stamp.modified_ns.to_le_bytes());
        out.extend_from_slice(&entry.stamp.changed_ns.to_le_bytes());
        out.extend_from_slice(&entry.stamp.inode.to_le_bytes());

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
        out.push(flags);

        if let Some(masked) = entry.judged_masked {
            out.extend_from_slice(&masked.to_le_bytes());
        }
        if let Some(lines) = entry.line_count {
            out.extend_from_slice(&lines.to_le_bytes());
        }
        if let Some(sha) = &entry.sha256 {
            out.extend_from_slice(sha);
        }
        match &entry.filter {
            PersistedFilter::Sorted(words) => {
                out.push(0);
                let len = u16::try_from(words.len()).unwrap_or(0);
                out.extend_from_slice(&len.to_le_bytes());
                for &w in words.iter().take(len as usize) {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            PersistedFilter::Bloom1K(words) => {
                out.push(1);
                for &w in words.iter() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            PersistedFilter::Bloom4K(words) => {
                out.push(2);
                for &w in words.iter() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            PersistedFilter::Bloom16K(words) => {
                out.push(3);
                for &w in words.iter() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
        }
    }
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }

    fn u16(&mut self) -> Option<u16> {
        let b: [u8; 2] = self.take(2)?.try_into().ok()?;
        Some(u16::from_le_bytes(b))
    }

    fn u32(&mut self) -> Option<u32> {
        let b: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Option<u64> {
        let b: [u8; 8] = self.take(8)?.try_into().ok()?;
        Some(u64::from_le_bytes(b))
    }

    fn bloom<const N: usize>(&mut self) -> Option<Box<[u64; N]>> {
        let raw = self.take(N * 8)?;
        let mut words = vec![0u64; N];
        for (slot, chunk) in words.iter_mut().zip(raw.as_chunks::<8>().0) {
            *slot = u64::from_le_bytes(*chunk);
        }
        words.into_boxed_slice().try_into().ok()
    }
}

/// Decode a binary shard produced by [`encode_directory_shard`]. Returns `None`
/// if the header, version, or payload is truncated or corrupt.
#[must_use]
pub fn decode_directory_shard(bytes: &[u8]) -> Option<Vec<PersistedFileIndex>> {
    let mut r = Reader { bytes, pos: 0 };
    if r.take(8)? != MAGIC {
        return None;
    }
    let count = r.u32()? as usize;
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let name_len = r.u16()? as usize;
        let file_name = std::str::from_utf8(r.take(name_len)?).ok()?.to_owned();
        let stamp = SourceStamp {
            size: r.u64()?,
            modified_ns: r.u64()?,
            changed_ns: r.u64()?,
            inode: r.u64()?,
        };
        let flags = r.u8()?;
        let ascii_only = (flags & FLAG_ASCII_ONLY) != 0;
        let judged_masked = if (flags & FLAG_HAS_JUDGED_MASKED) != 0 {
            Some(r.u32()?)
        } else {
            None
        };
        let line_count = if (flags & FLAG_HAS_LINE_COUNT) != 0 {
            Some(r.u32()?)
        } else {
            None
        };
        let sha256 = if (flags & FLAG_HAS_SHA256) != 0 {
            let arr: [u8; 32] = r.take(32)?.try_into().ok()?;
            Some(arr)
        } else {
            None
        };
        let filter = match r.u8()? {
            0 => {
                let len = r.u16()? as usize;
                let raw = r.take(len * 4)?;
                let mut items = Vec::with_capacity(len);
                for chunk in raw.as_chunks::<4>().0 {
                    items.push(u32::from_le_bytes(*chunk));
                }
                PersistedFilter::Sorted(items.into_boxed_slice())
            }
            1 => PersistedFilter::Bloom1K(r.bloom::<128>()?),
            2 => PersistedFilter::Bloom4K(r.bloom::<512>()?),
            3 => PersistedFilter::Bloom16K(r.bloom::<2048>()?),
            _ => return None,
        };
        out.push(PersistedFileIndex {
            file_name,
            stamp,
            ascii_only,
            judged_masked,
            line_count,
            sha256,
            filter,
        });
    }
    Some(out)
}
