//! OpenType `cmap` subtables: which glyph, if any, a face has for a code point.

use super::sfnt::{be_i16, be_u16, be_u32};

pub(super) fn cmap_has_codepoint(cmap: &[u8], cp: u32) -> bool {
    cmap_lookup_gid(cmap, cp).is_some()
}

pub(super) fn cmap_lookup_gid(cmap: &[u8], cp: u32) -> Option<u32> {
    let num_subtables = be_u16(cmap, 2)?;
    // Formats 4 and 6 cover the Basic Multilingual Plane only.
    let bmp = u16::try_from(cp).ok();
    for i in 0..usize::from(num_subtables) {
        let rec = 4 + i * 8;
        let platform_id = be_u16(cmap, rec)?;
        let encoding_id = be_u16(cmap, rec + 2)?;
        // Unicode (platform 0) or Windows Unicode BMP/UCS-4 (platform 3, encoding 1 or 10).
        let is_unicode = platform_id == 0 || (platform_id == 3 && matches!(encoding_id, 1 | 10));
        if !is_unicode {
            continue;
        }
        let Some(sub_off) = be_u32(cmap, rec + 4).and_then(|v| usize::try_from(v).ok()) else {
            continue;
        };
        let Some(sub) = cmap.get(sub_off..) else {
            continue;
        };
        let Some(format) = be_u16(sub, 0) else {
            continue;
        };
        let gid = match format {
            12 => cmap_format12_gid(sub, cp),
            4 => bmp.and_then(|cp| cmap_format4_gid(sub, cp)),
            13 => cmap_format13_gid(sub, cp),
            6 => bmp.and_then(|cp| cmap_format6_gid(sub, cp)),
            _ => None,
        };
        if let Some(id) = gid.filter(|&g| g != 0) {
            return Some(id);
        }
    }
    None
}

/// The group of a format 12 or 13 subtable that contains `cp`: its start code point and the
/// glyph field of the group.
fn segmented_group(sub: &[u8], cp: u32) -> Option<(u32, u32)> {
    let num_groups = be_u32(sub, 12).and_then(|v| usize::try_from(v).ok())?;
    let groups_end = 16usize.saturating_add(num_groups.saturating_mul(12));
    if sub.len() < groups_end {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = num_groups;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let off = 16 + mid * 12;
        let start = be_u32(sub, off).unwrap_or(u32::MAX);
        let end = be_u32(sub, off + 4).unwrap_or(0);
        if cp < start {
            hi = mid;
        } else if cp > end {
            lo = mid + 1;
        } else {
            return Some((start, be_u32(sub, off + 8).unwrap_or(0)));
        }
    }
    None
}

/// Segmented coverage: each group maps a range to consecutive glyphs.
fn cmap_format12_gid(sub: &[u8], cp: u32) -> Option<u32> {
    let (start, start_gid) = segmented_group(sub, cp)?;
    let gid = start_gid.wrapping_add(cp - start);
    (gid != 0).then_some(gid)
}

/// Many-to-one ranges: each group maps a range to one glyph.
fn cmap_format13_gid(sub: &[u8], cp: u32) -> Option<u32> {
    let (_, gid) = segmented_group(sub, cp)?;
    (gid != 0).then_some(gid)
}

/// A glyph id plus a format 4 delta, modulo 65536 as the format defines it.
fn add_delta(value: i32, delta: i32) -> u32 {
    ((value + delta) & 0xFFFF).cast_unsigned()
}

fn cmap_format4_gid(sub: &[u8], cp: u16) -> Option<u32> {
    let seg_count_x2 = be_u16(sub, 6).map(usize::from)?;
    if seg_count_x2 == 0 || !seg_count_x2.is_multiple_of(2) {
        return None;
    }
    let seg_count = seg_count_x2 / 2;
    let end_codes = 14usize;
    let start_codes = end_codes + seg_count_x2 + 2;
    let id_deltas = start_codes + seg_count_x2;
    let id_range_offsets = id_deltas + seg_count_x2;
    if sub.len() < id_range_offsets + seg_count_x2 {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = seg_count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let end = be_u16(sub, end_codes + mid * 2).unwrap_or(0);
        if cp > end {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= seg_count {
        return None;
    }
    let start = be_u16(sub, start_codes + lo * 2).unwrap_or(0xFFFF);
    let end = be_u16(sub, end_codes + lo * 2).unwrap_or(0);
    if cp < start || cp > end || start == 0xFFFF {
        return None;
    }
    let delta = i32::from(be_i16(sub, id_deltas + lo * 2).unwrap_or(0));
    let range_off_pos = id_range_offsets + lo * 2;
    let range_off = usize::from(be_u16(sub, range_off_pos).unwrap_or(0));
    let gid = if range_off == 0 {
        add_delta(i32::from(cp), delta)
    } else {
        let glyph_off = range_off_pos
            .saturating_add(range_off)
            .saturating_add(usize::from(cp - start) * 2);
        let raw_gid = be_u16(sub, glyph_off).unwrap_or(0);
        if raw_gid == 0 {
            0
        } else {
            add_delta(i32::from(raw_gid), delta)
        }
    };
    (gid != 0).then_some(gid)
}

fn cmap_format6_gid(sub: &[u8], cp: u16) -> Option<u32> {
    let first_code = be_u16(sub, 6)?;
    let entry_count = be_u16(sub, 8)?;
    if cp < first_code {
        return None;
    }
    let idx = cp - first_code;
    if idx >= entry_count {
        return None;
    }
    let gid = u32::from(be_u16(sub, 10 + usize::from(idx) * 2).unwrap_or(0));
    (gid != 0).then_some(gid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmap_format12_has(sub: &[u8], cp: u32) -> bool {
        cmap_format12_gid(sub, cp).is_some_and(|g| g != 0)
    }

    #[test]
    fn cmap_format12_binary_search_finds_and_rejects_codepoints() {
        let mut sub = Vec::new();
        sub.extend_from_slice(&12u16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());
        sub.extend_from_slice(&28u32.to_be_bytes());
        sub.extend_from_slice(&0u32.to_be_bytes());
        sub.extend_from_slice(&1u32.to_be_bytes());
        sub.extend_from_slice(&0x1F680u32.to_be_bytes());
        sub.extend_from_slice(&0x1F685u32.to_be_bytes());
        sub.extend_from_slice(&10u32.to_be_bytes());

        assert!(cmap_format12_has(&sub, 0x1F680));
        assert!(cmap_format12_has(&sub, 0x1F685));
        assert!(!cmap_format12_has(&sub, 0x1F67F));
        assert!(!cmap_format12_has(&sub, 0x1F686));
    }
}
