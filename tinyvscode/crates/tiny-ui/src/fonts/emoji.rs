//! Full-color emoji from the OS `sbix` table (macOS `Apple Color Emoji.ttc`), decoded as PNG.

use std::fs::File;
use std::path::{Path, PathBuf};

use super::MAX_CMAP_BYTES;
use super::MAX_SFNT_TABLES;
use super::cmap::cmap_lookup_gid;
use super::sfnt::{be_u16, be_u32, face_directory_offsets, read_slice_at};

/// Read-only handle to the OS color-emoji `sbix` strike (macOS `Apple Color Emoji.ttc`),
/// enabling full-color PNG emoji rendering via the already-linked `png` crate with `~40 KiB`
/// of resident metadata instead of `183 MiB` of font data or `vello_cpu/text` bloat.
pub struct ColorEmojiFont {
    path: PathBuf,
    cmap: Vec<u8>,
    strike_file_offset: u64,
    strike_len: usize,
}

impl ColorEmojiFont {
    pub fn open_system() -> Option<Self> {
        for candidate in [
            "/System/Library/Fonts/Apple Color Emoji.ttc",
            "/System/Library/Fonts/Apple Color Emoji.ttf",
        ] {
            let path = Path::new(candidate);
            if path.is_file()
                && let Some(opened) = Self::from_path(path)
            {
                return Some(opened);
            }
        }
        None
    }

    fn from_path(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let offsets = face_directory_offsets(&mut file)?;
        let dir_off = *offsets.first()?;
        let sfnt_hdr = read_slice_at(&mut file, dir_off, 12)?;
        let num_tables = be_u16(&sfnt_hdr, 4)?;
        if num_tables == 0 || num_tables > MAX_SFNT_TABLES {
            return None;
        }
        let records = read_slice_at(&mut file, dir_off + 12, usize::from(num_tables) * 16)?;

        let mut cmap: Option<Vec<u8>> = None;
        let mut sbix_loc: Option<(u64, usize)> = None;
        for t in 0..usize::from(num_tables) {
            let rec = t * 16;
            let tag = &records[rec..rec + 4];
            let off = u64::from(be_u32(&records, rec + 8)?);
            let len = usize::try_from(be_u32(&records, rec + 12)?).ok()?;
            if tag == b"cmap" && len > 0 && len <= MAX_CMAP_BYTES {
                cmap = read_slice_at(&mut file, off, len);
            } else if tag == b"sbix" && len >= 12 {
                sbix_loc = Some((off, len));
            }
        }
        let cmap = cmap?;
        let (sbix_off, sbix_len) = sbix_loc?;
        let (strike_rel_off, strike_len) = choose_sbix_strike(&mut file, sbix_off, sbix_len)?;

        Some(Self {
            path: path.to_path_buf(),
            cmap,
            strike_file_offset: sbix_off + strike_rel_off as u64,
            strike_len,
        })
    }

    /// The full-color bitmap of `ch` as the PNG file the system `sbix` emoji table holds for
    /// it. The caller decodes it with the image code it already has.
    pub fn glyph_png(&self, ch: char) -> Option<Vec<u8>> {
        let mut gid = cmap_lookup_gid(&self.cmap, u32::from(ch))?;
        let mut file = File::open(&self.path).ok()?;

        // Follow at most 2 `dupe` glyph aliases.
        for _ in 0..3 {
            let off_pos = 4usize.checked_add((gid as usize).checked_mul(4)?)?;
            if off_pos + 8 > self.strike_len {
                return None;
            }
            let pair = read_slice_at(&mut file, self.strike_file_offset + off_pos as u64, 8)?;
            let start = usize::try_from(be_u32(&pair, 0)?).ok()?;
            let end = usize::try_from(be_u32(&pair, 4)?).ok()?;
            let data_len = end.checked_sub(start)?;
            if data_len <= 8 || end > self.strike_len || data_len > (2 << 20) {
                return None;
            }
            let record =
                read_slice_at(&mut file, self.strike_file_offset + start as u64, data_len)?;
            let graphic_type = &record[4..8];
            let payload = &record[8..];
            if graphic_type == b"png " {
                return Some(payload.to_vec());
            } else if graphic_type == b"dupe" && payload.len() >= 2 {
                gid = u32::from(be_u16(payload, 0)?);
            } else {
                return None;
            }
        }
        None
    }
}

/// The strike closest to 48 ppem, preferring 32..=64: its offset in the `sbix` table and its
/// length.
fn choose_sbix_strike(file: &mut File, sbix_off: u64, sbix_len: usize) -> Option<(usize, usize)> {
    let hdr = read_slice_at(file, sbix_off, 8)?;
    let num_strikes = be_u32(&hdr, 4)?.min(32) as usize;
    if num_strikes == 0 {
        return None;
    }
    let raw_offsets = read_slice_at(file, sbix_off + 8, num_strikes * 4)?;
    let mut strikes: Vec<(usize, u16)> = Vec::with_capacity(num_strikes);
    for i in 0..num_strikes {
        let s_off = usize::try_from(be_u32(&raw_offsets, i * 4)?).ok()?;
        if s_off + 4 > sbix_len {
            continue;
        }
        let s_hdr = read_slice_at(file, sbix_off + s_off as u64, 4)?;
        let ppem = be_u16(&s_hdr, 0)?;
        strikes.push((s_off, ppem));
    }
    strikes.sort_by_key(|&(off, _)| off);
    let chosen_idx = strikes
        .iter()
        .enumerate()
        .min_by_key(|&(_, &(_, ppem))| {
            let in_band = if (32..=64).contains(&ppem) {
                0u32
            } else {
                1000u32
            };
            in_band + u32::from(ppem.abs_diff(48))
        })?
        .0;
    let start = strikes[chosen_idx].0;
    let end = strikes
        .get(chosen_idx + 1)
        .map_or(sbix_len, |&(next_off, _)| next_off);
    Some((start, end.checked_sub(start)?))
}
