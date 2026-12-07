//! Payload decoders: base64, bounded zlib, and the image formats an inline file may be.

use std::io::{Cursor, Read};
use std::sync::Arc;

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

#[cold]
pub(super) fn decompress_zlib_bounded(data: &[u8]) -> Option<Vec<u8>> {
    let decoder = flate2::read::ZlibDecoder::new(Cursor::new(data));
    let mut limited = decoder.take((MAX_DECOMPRESSED_BYTES + 1) as u64);
    let mut out = Vec::new();
    limited.read_to_end(&mut out).ok()?;
    (out.len() <= MAX_DECOMPRESSED_BYTES).then_some(out)
}

pub fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    let mut saw_pad = false;

    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            saw_pad = true;
            continue;
        }
        if saw_pad {
            return None;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            // The low byte of what is left: the next 8 decoded bits.
            out.push((buf >> bits).to_le_bytes()[0]);
        }
    }
    if bits >= 6 {
        return None;
    }
    Some(out)
}
