//! The Kitty graphics protocol: `ESC _ G <control> ; <base64> ESC \`, possibly in chunks.

use std::sync::Arc;

use super::decode::decompress_zlib_bounded;
use super::png::decode_png_bytes;
use super::{
    CellSizing, DecodedImage, MAX_ESCAPE_BUFFER_BYTES, MAX_IMAGE_DIMENSION, ScannerCommand,
    decode_base64,
};

#[derive(Clone, Debug, Default)]
struct KittyHeader {
    action: u8,       // 'T' (default), 't', 'p', 'd', 'q'
    transmission: u8, // 'd' (default), 'f', 't', 's'
    format: u32,      // 32 (default RGBA), 24 (RGB), 100 (PNG)
    compression: u8,  // 0 or 'z'
    more: bool,       // m=1
    id: Option<u32>,  // i=
    quiet: u8,        // q=0,1,2
    width: u32,       // s=
    height: u32,      // v=
    cols: Option<u16>,
    rows: Option<u16>,
    no_cursor_move: bool, // C=1
    delete_target: u8,    // d='a' (default) | 'i' | ...
}

impl KittyHeader {
    fn new_defaults() -> Self {
        Self {
            action: b'T',
            transmission: b'd',
            format: 32,
            ..Self::default()
        }
    }

    fn sizing(&self) -> CellSizing {
        CellSizing {
            cols: self.cols,
            rows: self.rows,
            do_not_move_cursor: self.no_cursor_move,
        }
    }
}

/// A chunked transmission (`m=1`) still waiting for its last chunk.
#[derive(Default)]
pub(super) struct PendingKitty {
    header: KittyHeader,
    b64_payload: Vec<u8>,
}

/// Reads one Kitty APC body (after the `G`). A chunk with `m=1` is kept in `pending` until
/// the last chunk arrives; the whole command then runs.
#[cold]
pub(super) fn handle_apc(
    pending: &mut Option<PendingKitty>,
    data: &[u8],
    commands: &mut Vec<ScannerCommand>,
) {
    let (ctrl_bytes, payload_bytes) = match data.iter().position(|&b| b == b';') {
        Some(semi) => (&data[..semi], &data[semi + 1..]),
        None => (data, &[][..]),
    };

    let mut hdr = if let Some(pending) = pending.as_ref() {
        let mut inherited = pending.header.clone();
        inherited.more = false;
        inherited
    } else {
        KittyHeader::new_defaults()
    };
    parse_kitty_control(ctrl_bytes, &mut hdr);

    if hdr.more {
        let entry = pending.get_or_insert_with(|| PendingKitty {
            header: hdr.clone(),
            b64_payload: Vec::new(),
        });
        entry.header = hdr;
        if entry.b64_payload.len().saturating_add(payload_bytes.len()) <= MAX_ESCAPE_BUFFER_BYTES {
            entry.b64_payload.extend_from_slice(payload_bytes);
        } else {
            *pending = None;
        }
        return;
    }

    let full_b64 = if let Some(mut pending) = pending.take() {
        if pending
            .b64_payload
            .len()
            .saturating_add(payload_bytes.len())
            > MAX_ESCAPE_BUFFER_BYTES
        {
            return;
        }
        pending.b64_payload.extend_from_slice(payload_bytes);
        pending.b64_payload
    } else {
        payload_bytes.to_vec()
    };
    run(&hdr, &full_b64, commands);
}

/// Runs a complete command: delete, place, or transmit / query.
fn run(hdr: &KittyHeader, full_b64: &[u8], commands: &mut Vec<ScannerCommand>) {
    match hdr.action {
        b'd' => {
            let target = if matches!(hdr.delete_target, b'i' | b'I') {
                hdr.id
            } else {
                None
            };
            commands.push(ScannerCommand::DeleteImages(target));
        }
        b'p' => {
            if let Some(id) = hdr.id {
                commands.push(ScannerCommand::PlaceImage {
                    id,
                    sizing: hdr.sizing(),
                });
                maybe_push_kitty_reply(hdr, None, commands);
            } else {
                maybe_push_kitty_reply(hdr, Some("ENOENT:missing image id"), commands);
            }
        }
        b'q' | b't' | b'T' => transmit(hdr, full_b64, commands),
        _ => {}
    }
}

/// A transmission (`t`, `T`) or a query (`q`): only inline payloads are read.
fn transmit(hdr: &KittyHeader, full_b64: &[u8], commands: &mut Vec<ScannerCommand>) {
    if hdr.transmission != b'd' {
        maybe_push_kitty_reply(
            hdr,
            Some("EBADF:only direct inline transmission (t=d) is permitted"),
            commands,
        );
        return;
    }
    if hdr.action == b'q' {
        // Validate payload if supplied, then respond OK so `kitten icat`, `chafa`,
        // `viu`, and `yazi` detect Kitty graphics support.
        let ok = full_b64.is_empty() || decode_kitty_image(hdr, full_b64).is_ok();
        if ok {
            maybe_push_kitty_reply(hdr, None, commands);
        } else {
            maybe_push_kitty_reply(hdr, Some("EINVAL:bad query payload"), commands);
        }
        return;
    }
    match decode_kitty_image(hdr, full_b64) {
        Ok(image) => {
            let place = (hdr.action == b'T').then_some(hdr.sizing());
            commands.push(ScannerCommand::StoreImage {
                id: hdr.id,
                image,
                place,
            });
            maybe_push_kitty_reply(hdr, None, commands);
        }
        Err(msg) => {
            maybe_push_kitty_reply(hdr, Some(msg), commands);
        }
    }
}

fn maybe_push_kitty_reply(
    hdr: &KittyHeader,
    error: Option<&str>,
    commands: &mut Vec<ScannerCommand>,
) {
    let Some(id) = hdr.id.filter(|&id| id > 0) else {
        return;
    };
    match error {
        None if hdr.quiet == 0 => {
            commands.push(ScannerCommand::PtyReply(
                format!("\x1b_Gi={id};OK\x1b\\").into_bytes(),
            ));
        }
        Some(err) if hdr.quiet < 2 => {
            commands.push(ScannerCommand::PtyReply(
                format!("\x1b_Gi={id};{err}\x1b\\").into_bytes(),
            ));
        }
        _ => {}
    }
}

fn parse_kitty_control(ctrl: &[u8], hdr: &mut KittyHeader) {
    for part in ctrl.split(|&b| b == b',') {
        let Some(eq) = part.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = &part[..eq];
        let val = &part[eq + 1..];
        if key.len() != 1 || val.is_empty() {
            continue;
        }
        let val_str = std::str::from_utf8(val).unwrap_or("");
        match key[0] {
            b'a' => hdr.action = val[0],
            b't' => hdr.transmission = val[0],
            b'f' => {
                if let Ok(f) = val_str.parse::<u32>() {
                    hdr.format = f;
                }
            }
            b'o' => hdr.compression = val[0],
            b'm' => hdr.more = val == b"1",
            b'i' => hdr.id = val_str.parse::<u32>().ok(),
            b'q' => hdr.quiet = val_str.parse::<u8>().unwrap_or(0),
            b's' => hdr.width = val_str.parse::<u32>().unwrap_or(0),
            b'v' => hdr.height = val_str.parse::<u32>().unwrap_or(0),
            b'c' => hdr.cols = val_str.parse::<u16>().ok().filter(|&n| n > 0),
            b'r' => hdr.rows = val_str.parse::<u16>().ok().filter(|&n| n > 0),
            b'C' => hdr.no_cursor_move = val == b"1",
            b'd' => hdr.delete_target = val[0],
            _ => {}
        }
    }
}

/// Whether `s=`/`v=` give a size a raw RGB or RGBA payload may have.
fn valid_dimensions(hdr: &KittyHeader) -> bool {
    !(hdr.width == 0
        || hdr.height == 0
        || hdr.width > MAX_IMAGE_DIMENSION
        || hdr.height > MAX_IMAGE_DIMENSION)
}

fn decode_kitty_image(hdr: &KittyHeader, b64: &[u8]) -> Result<DecodedImage, &'static str> {
    let raw_compressed = decode_base64(b64).ok_or("EINVAL:invalid base64")?;
    let raw = match hdr.compression {
        0 => raw_compressed,
        b'z' => decompress_zlib_bounded(&raw_compressed).ok_or("EINVAL:invalid zlib stream")?,
        _ => return Err("EINVAL:unsupported compression"),
    };

    match hdr.format {
        100 => decode_png_bytes(&raw).ok_or("EINVAL:invalid png"),
        32 => {
            if !valid_dimensions(hdr) {
                return Err("EINVAL:invalid dimensions");
            }
            let expected = (hdr.width as usize)
                .checked_mul(hdr.height as usize)
                .and_then(|px| px.checked_mul(4))
                .ok_or("EINVAL:dimensions overflow")?;
            if raw.len() != expected {
                return Err("EINVAL:rgba byte length mismatch");
            }
            Ok(DecodedImage {
                width: hdr.width,
                height: hdr.height,
                rgba: Arc::new(raw),
            })
        }
        24 => {
            if !valid_dimensions(hdr) {
                return Err("EINVAL:invalid dimensions");
            }
            let pixels = (hdr.width as usize)
                .checked_mul(hdr.height as usize)
                .ok_or("EINVAL:dimensions overflow")?;
            if raw.len() != pixels.saturating_mul(3) {
                return Err("EINVAL:rgb byte length mismatch");
            }
            let mut rgba = Vec::with_capacity(pixels * 4);
            for chunk in raw.chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            Ok(DecodedImage {
                width: hdr.width,
                height: hdr.height,
                rgba: Arc::new(rgba),
            })
        }
        _ => Err("EINVAL:unsupported pixel format"),
    }
}
