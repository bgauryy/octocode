//! The image formats and header dimensions a classification judges, sniffed
//! directly from PNG `IHDR` and JPEG `SOF` headers without external crates.

const PNG_IHDR_PREFIX: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const PNG_MIN_HEADER_LEN: usize = 33;
const JPEG_SOI_PREFIX: &[u8] = &[0xff, 0xd8, 0xff];

/// The format clasify judges under `assets` (a PNG with its IHDR, or a JPEG),
/// from the head of the bytes.
#[must_use]
pub fn judgeable_image_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(PNG_IHDR_PREFIX) && bytes.len() >= PNG_MIN_HEADER_LEN {
        Some("png")
    } else if bytes.starts_with(JPEG_SOI_PREFIX) {
        Some("jpeg")
    } else {
        None
    }
}

/// Whether `head` starts a PNG or JPEG image clasify accepts under `assets`.
#[must_use]
pub fn is_judgeable_image(head: &[u8]) -> bool {
    judgeable_image_format(head).is_some()
}

/// Pixel `(width, height)` read from a PNG `IHDR` or JPEG `SOF` header.
#[must_use]
pub fn judgeable_image_dimensions(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.starts_with(PNG_IHDR_PREFIX) && bytes.len() >= PNG_MIN_HEADER_LEN {
        let width = usize::try_from(u32::from_be_bytes([
            bytes[16], bytes[17], bytes[18], bytes[19],
        ]))
        .ok()?;
        let height = usize::try_from(u32::from_be_bytes([
            bytes[20], bytes[21], bytes[22], bytes[23],
        ]))
        .ok()?;
        return Some((width, height));
    }
    if bytes.starts_with(JPEG_SOI_PREFIX) {
        return jpeg_dimensions(bytes);
    }
    None
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut pos = 2_usize;
    loop {
        if bytes.get(pos) != Some(&0xff) {
            return None;
        }
        while bytes.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let marker = *bytes.get(pos)?;
        pos += 1;
        match marker {
            // Stuffed zero outside entropy data, EOI, or SOS before any SOF.
            0x00 | 0xd9 | 0xda => return None,
            // Standalone markers carry no two-byte length.
            0x01 | 0xd0..=0xd8 => continue,
            _ => {}
        }
        let seg_len = usize::from(u16::from_be_bytes([*bytes.get(pos)?, *bytes.get(pos + 1)?]));
        if seg_len < 2 || bytes.len().saturating_sub(pos) < seg_len {
            return None;
        }
        // SOF0..SOF15 (excluding 0xC4 DHT, 0xC8 JPG, 0xCC DAC) and 0xDE DHP.
        if matches!(
            marker,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf | 0xde
        ) {
            if seg_len < 7 {
                return None;
            }
            let height = usize::from(u16::from_be_bytes([bytes[pos + 3], bytes[pos + 4]]));
            let width = usize::from(u16::from_be_bytes([bytes[pos + 5], bytes[pos + 6]]));
            return Some((width, height));
        }
        pos += seg_len;
    }
}

#[cfg(test)]
mod tests;
