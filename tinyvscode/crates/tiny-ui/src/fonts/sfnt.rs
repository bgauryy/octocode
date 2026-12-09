//! Streaming `File` + `Seek` OpenType/TTC prober and face extractor.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::cmap::cmap_has_codepoint;
use super::{MAX_CMAP_BYTES, MAX_EXTRACTED_FACE_BYTES, MAX_SFNT_TABLES, MAX_TTC_FACES};

pub(super) fn read_slice_at(file: &mut File, offset: u64, len: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

pub(super) fn be_u16(data: &[u8], offset: usize) -> Option<u16> {
    let slice = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

pub(super) fn be_i16(data: &[u8], offset: usize) -> Option<i16> {
    let slice = data.get(offset..offset.checked_add(2)?)?;
    Some(i16::from_be_bytes([slice[0], slice[1]]))
}

pub(super) fn be_u32(data: &[u8], offset: usize) -> Option<u32> {
    let slice = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(super) fn face_directory_offsets(file: &mut File) -> Option<Vec<u64>> {
    let hdr = read_slice_at(file, 0, 12)?;
    if &hdr[0..4] == b"ttcf" {
        let count = be_u32(&hdr, 8)?.min(MAX_TTC_FACES);
        let raw = read_slice_at(file, 12, (count as usize) * 4)?;
        let mut offsets = Vec::with_capacity(count as usize);
        for i in 0..(count as usize) {
            offsets.push(u64::from(be_u32(&raw, i * 4)?));
        }
        Some(offsets)
    } else {
        Some(vec![0])
    }
}

fn read_into_scratch(file: &mut File, offset: u64, len: usize, buf: &mut Vec<u8>) -> Option<()> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    buf.resize(len, 0);
    file.read_exact(buf).ok()
}

/// Probes only the sfnt directory and `cmap` table of each uninstalled face in `file`,
/// reusing `cmap_scratch` so multi-face `.ttc` probes do not churn allocator magazines.
pub(super) fn probe_file_for_char(
    file: &mut File,
    ch: char,
    installed: &HashSet<(PathBuf, u32)>,
    path: &Path,
    cmap_scratch: &mut Vec<u8>,
) -> Option<u32> {
    let offsets = face_directory_offsets(file)?;
    let cp = u32::from(ch);
    let mut records = Vec::new();
    for (face_idx, &dir_off) in (0u32..).zip(offsets.iter()) {
        if installed.contains(&(path.to_path_buf(), face_idx)) {
            continue;
        }
        let sfnt_hdr = read_slice_at(file, dir_off, 12)?;
        let num_tables = be_u16(&sfnt_hdr, 4)?;
        if num_tables == 0 || num_tables > MAX_SFNT_TABLES {
            continue;
        }
        read_into_scratch(
            file,
            dir_off + 12,
            usize::from(num_tables) * 16,
            &mut records,
        )?;
        // Only register faces with scalable vector outlines (`glyf`, `CFF `, `CFF2`) in
        // `epaint`; bitmap-only `sbix` emoji fonts are rendered in full RGBA color by
        // `ColorEmojiFont` without needing `vello_cpu/text`.
        let mut has_outlines = false;
        let mut cmap_span: Option<(u64, usize)> = None;
        for t in 0..usize::from(num_tables) {
            let rec = t * 16;
            match &records[rec..rec + 4] {
                b"glyf" | b"CFF " | b"CFF2" => has_outlines = true,
                b"cmap" => {
                    let cmap_off = u64::from(be_u32(&records, rec + 8)?);
                    let cmap_len = usize::try_from(be_u32(&records, rec + 12)?).ok()?;
                    cmap_span = Some((cmap_off, cmap_len));
                }
                _ => {}
            }
        }
        if !has_outlines {
            continue;
        }
        if let Some((cmap_off, cmap_len)) = cmap_span
            && cmap_len > 0
            && cmap_len <= MAX_CMAP_BYTES
            && read_into_scratch(file, cmap_off, cmap_len, cmap_scratch).is_some()
            && cmap_has_codepoint(cmap_scratch, cp)
        {
            return Some(face_idx);
        }
    }
    None
}

/// An offset or length inside an extracted face, which is at most
/// [`MAX_EXTRACTED_FACE_BYTES`], as the 4 bytes of a table record.
fn face_u32(value: usize) -> [u8; 4] {
    u32::try_from(value)
        .expect("invariant: an extracted face is at most MAX_EXTRACTED_FACE_BYTES")
        .to_be_bytes()
}

/// Builds a standalone single-face OpenType font (`index = 0`) for `face_index`.
///
/// For single-face `.ttf`/`.otf` files within budget without oversized `sbix`, reads the file
/// directly. For `.ttc` collections or fonts with giant `sbix` tables (such as macOS's `183 MiB`
/// `Apple Color Emoji.ttc`), copies only the single face's tables and trims `sbix` to one
/// terminal-scale strike (`<= 64 ppem`).
pub(super) fn extract_single_face(file: &mut File, face_index: u32) -> Option<Vec<u8>> {
    let file_len = file.metadata().ok()?.len();
    let offsets = face_directory_offsets(file)?;
    let &dir_off = offsets.get(face_index as usize)?;

    // Fast path: standalone `.ttf`/`.otf` <= 24 MiB can be read directly without reassembly.
    if offsets.len() == 1 && dir_off == 0 && file_len <= (24 << 20) {
        let len = usize::try_from(file_len).ok()?;
        return read_slice_at(file, 0, len);
    }

    let sfnt_hdr = read_slice_at(file, dir_off, 12)?;
    let num_tables = be_u16(&sfnt_hdr, 4)?;
    if num_tables == 0 || num_tables > MAX_SFNT_TABLES {
        return None;
    }
    let table_count = usize::from(num_tables);
    let records = read_slice_at(file, dir_off + 12, table_count * 16)?;

    let header_bytes = 12usize + table_count * 16;
    let mut total_bytes = header_bytes;
    let mut spans: Vec<([u8; 4], u32, u64, usize)> = Vec::with_capacity(table_count);
    for t in 0..table_count {
        let rec = t * 16;
        let tag = [
            records[rec],
            records[rec + 1],
            records[rec + 2],
            records[rec + 3],
        ];
        let checksum = be_u32(&records, rec + 4)?;
        let off = u64::from(be_u32(&records, rec + 8)?);
        let len = usize::try_from(be_u32(&records, rec + 12)?).ok()?;
        let padded = (len + 3) & !3;
        total_bytes = total_bytes.checked_add(padded)?;
        if total_bytes > MAX_EXTRACTED_FACE_BYTES {
            return None;
        }
        spans.push((tag, checksum, off, len));
    }

    // Stream each table directly into one final buffer with zero intermediate Vec allocations.
    let mut out = vec![0u8; total_bytes];
    out[..12].copy_from_slice(&sfnt_hdr);
    let mut running_offset = header_bytes;
    for (idx, &(tag, checksum, _, len)) in spans.iter().enumerate() {
        let dir_pos = 12 + idx * 16;
        out[dir_pos..dir_pos + 4].copy_from_slice(&tag);
        out[dir_pos + 4..dir_pos + 8].copy_from_slice(&checksum.to_be_bytes());
        out[dir_pos + 8..dir_pos + 12].copy_from_slice(&face_u32(running_offset));
        out[dir_pos + 12..dir_pos + 16].copy_from_slice(&face_u32(len));
        running_offset += (len + 3) & !3;
    }
    let mut write_pos = header_bytes;
    for &(_, _, off, len) in &spans {
        file.seek(SeekFrom::Start(off)).ok()?;
        file.read_exact(&mut out[write_pos..write_pos + len]).ok()?;
        write_pos += (len + 3) & !3;
    }
    Some(out)
}
