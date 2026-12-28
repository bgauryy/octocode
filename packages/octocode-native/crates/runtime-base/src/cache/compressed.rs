//! [`CompressedCodec`]: an inner codec's bytes in a checked `OCZ1` frame,
//! DEFLATE-compressed (zlib-rs, fast level) when that makes them smaller.
//!
//! The frame is `b"OCZ1"`, a flags byte (`0` raw, `1` DEFLATE), the inner
//! bytes' length and their CRC-32, both `u32` little-endian, then the
//! payload. A read that finds anything else (another magic or flag, a length
//! over the store's budget or other than the payload inflates to, a checksum
//! mismatch) is a miss: the store discards the entry and its caller computes
//! the value again.
use super::{DiskCodec, JsonCodec};
use std::io::{Read as _, Write as _};
use std::marker::PhantomData;

/// `Inner`'s bytes, framed and compressed ([`self`]).
pub struct CompressedCodec<Inner = JsonCodec>(PhantomData<Inner>);

const MAGIC: [u8; 4] = *b"OCZ1";
const RAW: u8 = 0;
const DEFLATE: u8 = 1;
/// Magic, flags, length and checksum.
const HEADER_BYTES: usize = MAGIC.len() + 1 + 4 + 4;
/// Inner bytes shorter than this are stored raw: a DEFLATE stream's own
/// block header and Huffman tables outweigh what it could save.
const MIN_DEFLATE_BYTES: usize = 64;
/// DEFLATE's largest expansion (a 258-byte match per 2-bit code, about
/// 1032:1): the most bytes a payload can inflate to, so a corrupt length
/// never reserves more than the payload could fill.
const MAX_INFLATE_RATIO: usize = 1032;

impl<V, Inner: DiskCodec<V>> DiskCodec<V> for CompressedCodec<Inner> {
    fn encode(value: &V, limit: u64) -> Option<Vec<u8>> {
        let raw = Inner::encode(value, limit)?;
        if u64::try_from(raw.len()).ok()? > limit {
            return None;
        }
        let raw_len = u32::try_from(raw.len()).ok()?;
        let crc = crc32fast::hash(&raw);
        if raw.len() >= MIN_DEFLATE_BYTES {
            // Pre-write the 13-byte `OCZ1` header directly into the encoder
            // buffer so compressed bytes land in place with zero extra copy.
            let mut framed = Vec::with_capacity(HEADER_BYTES + raw.len() / 4);
            write_header(&mut framed, DEFLATE, raw_len, crc);
            let mut encoder =
                flate2::write::DeflateEncoder::new(framed, flate2::Compression::fast());
            encoder.write_all(&raw).ok()?;
            let framed = encoder.finish().ok()?;
            if framed.len() - HEADER_BYTES < raw.len() {
                return Some(framed);
            }
        }
        Some(frame(RAW, raw_len, crc, &raw))
    }

    fn decode(bytes: &[u8], limit: u64) -> Option<V> {
        let (header, payload) = bytes.split_at_checked(HEADER_BYTES)?;
        let (magic, rest) = header.split_at(MAGIC.len());
        let (&flags, rest) = rest.split_first()?;
        let (raw_len, crc) = rest.split_at(4);
        let raw_len = u32::from_le_bytes(raw_len.try_into().ok()?);
        let crc = u32::from_le_bytes(crc.try_into().ok()?);
        if magic != MAGIC || u64::from(raw_len) > limit {
            return None;
        }
        let raw_len = usize::try_from(raw_len).ok()?;
        let inflated;
        let raw = match flags {
            RAW => payload,
            DEFLATE => {
                let mut decoder = flate2::bufread::DeflateDecoder::new(payload);
                let mut out = Vec::with_capacity(
                    raw_len.min(payload.len().saturating_mul(MAX_INFLATE_RATIO)),
                );
                // One byte past the length tells a longer stream apart.
                (&mut decoder)
                    .take(u64::try_from(raw_len).ok()?.saturating_add(1))
                    .read_to_end(&mut out)
                    .ok()?;
                // Bytes after the stream are no part of any frame written.
                if u64::try_from(payload.len()).ok()? != decoder.total_in() {
                    return None;
                }
                inflated = out;
                &inflated[..]
            }
            _ => return None,
        };
        if raw.len() != raw_len || crc32fast::hash(raw) != crc {
            return None;
        }
        Inner::decode(raw, limit)
    }

    /// The inflated length a frame states, which [`Self::decode`] checked.
    fn decoded_bytes(bytes: &[u8]) -> usize {
        bytes
            .get(MAGIC.len() + 1..MAGIC.len() + 5)
            .and_then(|len| len.try_into().ok())
            .map_or(bytes.len(), |len| u32::from_le_bytes(len) as usize)
    }
}

fn write_header(buf: &mut Vec<u8>, flags: u8, raw_len: u32, crc: u32) {
    buf.extend_from_slice(&MAGIC);
    buf.push(flags);
    buf.extend_from_slice(&raw_len.to_le_bytes());
    buf.extend_from_slice(&crc.to_le_bytes());
}

/// `payload` behind its header.
fn frame(flags: u8, raw_len: u32, crc: u32, payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(HEADER_BYTES + payload.len());
    write_header(&mut framed, flags, raw_len, crc);
    framed.extend_from_slice(payload);
    framed
}

/// The bytes of an entry or link file with its `OCZ1` value inflated (its
/// header line kept), or `None` when `file` holds no frame: what a test
/// scanning the home for text it wrote must read.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn inflated_entry(file: &[u8]) -> Option<Vec<u8>> {
    let value = memchr::memchr(b'\n', file)? + 1;
    let frame = file.get(value..)?;
    let raw = CompressedCodec::<RawBytes>::decode(frame, u64::MAX)?;
    Some([&file[..value], &raw].concat())
}

/// Inflates the `OCZ1` frame of `file`, applies `edit` to the inner value
/// bytes, and re-encodes a valid `OCZ1` frame behind the original header line.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn rewrite_entry(file: &[u8], edit: impl FnOnce(&mut Vec<u8>)) -> Option<Vec<u8>> {
    let value = memchr::memchr(b'\n', file)? + 1;
    let frame = file.get(value..)?;
    let mut raw = CompressedCodec::<RawBytes>::decode(frame, u64::MAX)?;
    edit(&mut raw);
    let reframed = CompressedCodec::<RawBytes>::encode(&raw, u64::MAX)?;
    Some([&file[..value], &reframed].concat())
}

#[cfg(any(test, feature = "test-support"))]
struct RawBytes;

#[cfg(any(test, feature = "test-support"))]
impl DiskCodec<Vec<u8>> for RawBytes {
    fn encode(value: &Vec<u8>, _limit: u64) -> Option<Vec<u8>> {
        Some(value.clone())
    }
    fn decode(bytes: &[u8], _limit: u64) -> Option<Vec<u8>> {
        Some(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests;
