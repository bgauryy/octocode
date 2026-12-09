//! A bounded PNG decoder: every color type and bit depth, Adam7 interlacing, `tRNS`.

use std::sync::Arc;

use super::decode::decompress_zlib_bounded;
use super::{DecodedImage, MAX_DECOMPRESSED_BYTES, MAX_IMAGE_DIMENSION};

/// What the `IHDR`, `PLTE`, `tRNS` and `IDAT` chunks say.
struct Chunks<'a> {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    interlace: u8,
    plte: &'a [u8],
    trns: &'a [u8],
    idat: Vec<u8>,
}

/// Walks the chunks after the signature, up to `IEND`. `None` for a malformed or oversized
/// file.
fn read_chunks(bytes: &[u8]) -> Option<Chunks<'_>> {
    let mut pos = 8usize;
    let mut chunks = Chunks {
        width: 0,
        height: 0,
        bit_depth: 0,
        color_type: 0,
        interlace: 0,
        plte: &[],
        trns: &[],
        idat: Vec::new(),
    };
    let mut saw_ihdr = false;

    while let Some(hdr) = bytes.get(pos..pos.checked_add(8)?) {
        let len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
        let ctype = &hdr[4..8];
        let data_start = pos.checked_add(8)?;
        let data_end = data_start.checked_add(len)?;
        let next_pos = data_end.checked_add(4)?;
        let cdata = bytes.get(data_start..data_end)?;
        match ctype {
            b"IHDR" if len >= 13 && !saw_ihdr => {
                chunks.width = u32::from_be_bytes([cdata[0], cdata[1], cdata[2], cdata[3]]);
                chunks.height = u32::from_be_bytes([cdata[4], cdata[5], cdata[6], cdata[7]]);
                chunks.bit_depth = cdata[8];
                chunks.color_type = cdata[9];
                if cdata[10] != 0 || cdata[11] != 0 || cdata[12] > 1 {
                    return None;
                }
                chunks.interlace = cdata[12];
                if chunks.width == 0
                    || chunks.height == 0
                    || chunks.width > MAX_IMAGE_DIMENSION
                    || chunks.height > MAX_IMAGE_DIMENSION
                {
                    return None;
                }
                saw_ihdr = true;
            }
            b"PLTE" => chunks.plte = cdata,
            b"tRNS" => chunks.trns = cdata,
            b"IDAT" => {
                if chunks.idat.len().saturating_add(cdata.len()) > MAX_DECOMPRESSED_BYTES {
                    return None;
                }
                chunks.idat.extend_from_slice(cdata);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = next_pos;
    }

    if !saw_ihdr || chunks.idat.is_empty() {
        return None;
    }
    Some(chunks)
}

/// The Paeth predictor: whichever of left, up and up-left is nearest to their estimate.
fn paeth(left: u8, up: u8, up_left: u8) -> u8 {
    let estimate = i32::from(left) + i32::from(up) - i32::from(up_left);
    let to_left = (estimate - i32::from(left)).abs();
    let to_up = (estimate - i32::from(up)).abs();
    let to_up_left = (estimate - i32::from(up_left)).abs();
    if to_left <= to_up && to_left <= to_up_left {
        left
    } else if to_up <= to_up_left {
        up
    } else {
        up_left
    }
}

/// Undoes the row filter `ftype` of `scan` into `cur`, given the row above in `prev`.
/// `None` for an unknown filter.
fn unfilter(ftype: u8, scan: &[u8], prev: &[u8], cur: &mut [u8], bpp: usize) -> Option<()> {
    for i in 0..cur.len() {
        let raw = scan[i];
        let left = if i >= bpp { cur[i - bpp] } else { 0 };
        let up = prev[i];
        let up_left = if i >= bpp { prev[i - bpp] } else { 0 };
        cur[i] = match ftype {
            0 => raw,
            1 => raw.wrapping_add(left),
            2 => raw.wrapping_add(up),
            // The floor of the mean, without widening.
            3 => raw.wrapping_add((left >> 1) + (up >> 1) + (left & up & 1)),
            4 => raw.wrapping_add(paeth(left, up, up_left)),
            _ => return None,
        };
    }
    Some(())
}

/// How one unfiltered row is read: sample depth, channels and palette.
struct Layout<'a> {
    bit_depth: u8,
    color_type: u8,
    channels: usize,
    plte: &'a [u8],
    trns: &'a [u8],
}

impl Layout<'_> {
    /// Channel `ch_idx` of pixel `px` of the row `cur`, scaled to 8 bits (palette indexes
    /// stay indexes).
    fn sample(&self, cur: &[u8], px: usize, ch_idx: usize) -> u8 {
        let channels = self.channels;
        match self.bit_depth {
            8 => cur[px * channels + ch_idx],
            16 => cur[(px * channels + ch_idx) * 2],
            1 | 2 | 4 => {
                let bit_idx = (px * channels + ch_idx) * usize::from(self.bit_depth);
                let byte = cur[bit_idx >> 3];
                let shift = 8 - usize::from(self.bit_depth) - (bit_idx & 7);
                let mask = (1u8 << self.bit_depth) - 1;
                let v = (byte >> shift) & mask;
                if self.color_type == 3 {
                    v
                } else {
                    // `v <= mask`, so the scaled value is at most 255.
                    u8::try_from((u16::from(v) * 255) / u16::from(mask)).unwrap_or(u8::MAX)
                }
            }
            _ => 0,
        }
    }

    /// Pixel `px` of the row `cur` as RGBA.
    fn pixel(&self, cur: &[u8], px: usize) -> Option<[u8; 4]> {
        let sample = |ch_idx: usize| self.sample(cur, px, ch_idx);
        let trns = self.trns;
        Some(match self.color_type {
            6 => [sample(0), sample(1), sample(2), sample(3)],
            2 => {
                let (r, g, b) = (sample(0), sample(1), sample(2));
                let a = if trns.len() >= 6 && r == trns[1] && g == trns[3] && b == trns[5] {
                    0
                } else {
                    255
                };
                [r, g, b, a]
            }
            0 => {
                let g = sample(0);
                let a = if trns.len() >= 2 && g == trns[1] {
                    0
                } else {
                    255
                };
                [g, g, g, a]
            }
            4 => {
                let g = sample(0);
                [g, g, g, sample(1)]
            }
            3 => {
                let idx = usize::from(sample(0));
                let rgb = self.plte.get(idx * 3..idx * 3 + 3).unwrap_or(&[0, 0, 0]);
                let a = trns.get(idx).copied().unwrap_or(255);
                [rgb[0], rgb[1], rgb[2], a]
            }
            _ => return None,
        })
    }
}

#[cold]
pub(super) fn decode_png_bytes(bytes: &[u8]) -> Option<DecodedImage> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let chunks = read_chunks(bytes)?;
    let (width, height, bit_depth) = (chunks.width, chunks.height, chunks.bit_depth);
    let channels: usize = match (chunks.color_type, bit_depth) {
        (0, 1 | 2 | 4 | 8 | 16) => 1,
        (2, 8 | 16) => 3,
        (3, 1 | 2 | 4 | 8) if !chunks.plte.is_empty() => 1,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return None,
    };
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let out_bytes = pixel_count.checked_mul(4)?;
    if out_bytes > MAX_DECOMPRESSED_BYTES {
        return None;
    }

    let raw = decompress_zlib_bounded(&chunks.idat)?;
    let layout = Layout {
        bit_depth,
        color_type: chunks.color_type,
        channels,
        plte: chunks.plte,
        trns: chunks.trns,
    };
    let bpp_bits = channels * usize::from(bit_depth);
    let bpp = bpp_bits.div_ceil(8);
    let mut rgba = vec![0u8; out_bytes];
    let mut raw_pos = 0usize;

    let passes: &[(u32, u32, u32, u32)] = if chunks.interlace == 0 {
        &[(0, 0, 1, 1)]
    } else {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    };

    for &(x0, y0, dx, dy) in passes {
        if x0 >= width || y0 >= height {
            continue;
        }
        let pw = (width - x0).div_ceil(dx) as usize;
        let ph = (height - y0).div_ceil(dy) as usize;
        let row_bytes = (pw * bpp_bits).div_ceil(8);
        let mut prev = vec![0u8; row_bytes];
        let mut cur = vec![0u8; row_bytes];

        for py in 0..ph {
            let ftype = *raw.get(raw_pos)?;
            let scan = raw.get(raw_pos + 1..raw_pos.checked_add(1 + row_bytes)?)?;
            raw_pos += 1 + row_bytes;
            unfilter(ftype, scan, &prev, &mut cur, bpp)?;

            let dst_y = (y0 as usize) + py * (dy as usize);
            for px in 0..pw {
                let dst_x = (x0 as usize) + px * (dx as usize);
                let out_idx = (dst_y * (width as usize) + dst_x) * 4;
                let pixel = layout.pixel(&cur, px)?;
                rgba[out_idx..out_idx + 4].copy_from_slice(&pixel);
            }
            prev.copy_from_slice(&cur);
        }
    }

    Some(DecodedImage {
        width,
        height,
        rgba: Arc::new(rgba),
    })
}
