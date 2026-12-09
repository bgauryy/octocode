//! Payload decoders: base64, bounded zlib, and the image formats an inline file may be.

use std::io::{Cursor, Read as _};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

use super::png::decode_png_bytes;
use super::{DecodedImage, MAX_DECOMPRESSED_BYTES, MAX_IMAGE_DIMENSION};

pub fn decode_png_or_pnm(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png_bytes(bytes)
    } else if bytes.starts_with(b"P6") {
        decode_ppm_p6(bytes)
    } else {
        None
    }
}

fn decode_ppm_p6(bytes: &[u8]) -> Option<DecodedImage> {
    // Simple binary PPM (`P6 <width> <height> <maxval>\n<rgb...>`) used by lightweight CLI tools.
    let mut pos = 2usize;
    let mut next_token = |data: &[u8]| -> Option<u32> {
        while pos < data.len() {
            if data[pos] == b'#' {
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }
            } else if data[pos].is_ascii_whitespace() {
                pos += 1;
            } else {
                break;
            }
        }
        let start = pos;
        while pos < data.len() && data[pos].is_ascii_digit() {
            pos += 1;
        }
        std::str::from_utf8(data.get(start..pos)?)
            .ok()?
            .parse::<u32>()
            .ok()
    };
    let width = next_token(bytes)?;
    let height = next_token(bytes)?;
    let maxval = next_token(bytes)?;
    if maxval != 255
        || width == 0
        || height == 0
        || width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
    {
        return None;
    }
    if !bytes.get(pos)?.is_ascii_whitespace() {
        return None;
    }
    pos += 1;
    let pixels = (width as usize).checked_mul(height as usize)?;
    let rgb = bytes.get(pos..pos.checked_add(pixels * 3)?)?;
    let mut rgba = Vec::with_capacity(pixels * 4);
    for px in rgb.chunks_exact(3) {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    Some(DecodedImage {
        width,
        height,
        rgba: Arc::new(rgba),
    })
}

/// Bounded zlib inflater returning `None` on malformed streams or payloads exceeding
/// [`MAX_DECOMPRESSED_BYTES`].
#[cold]
pub(super) fn decompress_zlib_bounded(data: &[u8]) -> Option<Vec<u8>> {
    let limit = u64::try_from(MAX_DECOMPRESSED_BYTES.saturating_add(1)).ok()?;
    let decoder = flate2::read::ZlibDecoder::new(Cursor::new(data));
    let mut limited = decoder.take(limit);
    let mut out = Vec::with_capacity(
        data.len()
            .saturating_mul(2)
            .min(MAX_DECOMPRESSED_BYTES)
            .min(64 << 10),
    );
    limited.read_to_end(&mut out).ok()?;
    (out.len() <= MAX_DECOMPRESSED_BYTES).then_some(out)
}

/// Bounded Base64 (standard + URL-safe, indifferent padding) decoder rejecting oversized inputs
/// before allocating.
pub fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    const ENGINE: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );

    let max_encoded = (MAX_DECOMPRESSED_BYTES / 3 + 2) * 4;
    // Fast path for standard Kitty payloads without whitespace or URL-safe `-`/`_` bytes:
    // decodes directly from `input` without allocating or copying an intermediate Vec<u8>.
    if !input
        .iter()
        .any(|&b| b.is_ascii_whitespace() || b == b'-' || b == b'_')
    {
        if input.len() > max_encoded {
            return None;
        }
        let decoded = ENGINE.decode(input).ok()?;
        return (decoded.len() <= MAX_DECOMPRESSED_BYTES).then_some(decoded);
    }

    let mut normalized = Vec::with_capacity(input.len().min(max_encoded + 4));
    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if normalized.len() >= max_encoded {
            return None;
        }
        normalized.push(match b {
            b'-' => b'+',
            b'_' => b'/',
            other => other,
        });
    }
    let decoded = ENGINE.decode(&normalized).ok()?;
    (decoded.len() <= MAX_DECOMPRESSED_BYTES).then_some(decoded)
}
