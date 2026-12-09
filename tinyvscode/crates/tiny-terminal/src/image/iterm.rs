//! `iTerm2` inline images: `OSC 1337 ; File=[k=v;...]:<base64> BEL`.

use super::{CellSizing, ScannerCommand, decode_base64, decode_png_or_pnm};

/// Reads the body after `1337;`. Only `inline=1` files are shown; others are dropped.
pub(super) fn handle_osc(body: &[u8], commands: &mut Vec<ScannerCommand>) {
    // Format: `File=[k=v;...]:<base64>`
    let Some(rest) = body.strip_prefix(b"File=") else {
        return;
    };
    let Some(colon) = rest.iter().position(|&b| b == b':') else {
        return;
    };
    let params = &rest[..colon];
    let b64 = &rest[colon + 1..];

    let mut inline = false;
    let mut cols: Option<u16> = None;
    let mut rows: Option<u16> = None;

    for pair in params.split(|&b| b == b';') {
        let Some(eq) = pair.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = &pair[..eq];
        let val = std::str::from_utf8(&pair[eq + 1..]).unwrap_or("");
        match key {
            b"inline" => inline = val == "1",
            b"width" => cols = parse_iterm_cell_dim(val),
            b"height" => rows = parse_iterm_cell_dim(val),
            _ => {}
        }
    }
    if !inline {
        return;
    }
    let Some(bytes) = decode_base64(b64) else {
        return;
    };
    let Some(image) = decode_png_or_pnm(&bytes) else {
        return;
    };
    commands.push(ScannerCommand::StoreImage {
        id: None,
        image,
        place: Some(CellSizing {
            cols,
            rows,
            do_not_move_cursor: false,
        }),
    });
}

/// A `width=`/`height=` in cells: `N`, or `Npx` at 9 pixels a cell; `auto` and `N%` give
/// `None` (the image's own size).
fn parse_iterm_cell_dim(spec: &str) -> Option<u16> {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") || trimmed.ends_with('%') {
        return None;
    }
    if let Some(px_str) = trimmed.strip_suffix("px") {
        let px = px_str.parse::<u32>().ok()?;
        // Clamped to 1..=512 first, so the conversion always succeeds.
        return u16::try_from(px.div_ceil(9).clamp(1, 512)).ok();
    }
    trimmed.parse::<u16>().ok().filter(|&n| n > 0)
}
