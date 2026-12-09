//! The daemon's wire protocol: a tag byte and a 4-byte big-endian length before each payload,
//! and the length-prefixed fields inside payloads.

use std::io::{Read, Write};

/// Maximum wire frame payload accepted over the Unix domain socket (`2 MiB`).
const MAX_FRAME_BYTES: usize = 2 << 20;
/// Protocol version carried in `TAG_PING` / `TAG_PONG` handshakes.
pub(super) const WIRE_VERSION: u8 = 1;

// Binary wire frame tags:
pub(super) const TAG_RAW_INPUT: u8 = 2;
pub(super) const TAG_RAW_OUTPUT: u8 = 3;
pub(super) const TAG_RESIZE: u8 = 4;
pub(super) const TAG_DETACH: u8 = 5;
pub(super) const TAG_PING: u8 = 10;
pub(super) const TAG_PONG: u8 = 11;
pub(super) const TAG_SPAWN: u8 = 12;
pub(super) const TAG_ATTACH: u8 = 13;
pub(super) const TAG_KILL: u8 = 14;
pub(super) const TAG_KILLED: u8 = 15;
pub(super) const TAG_READY: u8 = 16;
pub(super) const TAG_NOT_FOUND: u8 = 17;
pub(super) const TAG_ERROR: u8 = 18;
pub(super) const TAG_FG_PROC: u8 = 19;
pub(super) const TAG_EXITED: u8 = 20;
pub(super) const TAG_LIST: u8 = 21;
pub(super) const TAG_SESSIONS: u8 = 22;

/// Metadata of one live or exited PTY session hosted inside `--pty-daemon`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaemonSessionInfo {
    pub id: u64,
    pub shell_pid: u32,
    pub attached: bool,
    pub exited: Option<i32>,
}

pub(super) fn write_frame(writer: &mut impl Write, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame payload too large")
    })?;
    let mut hdr = [0u8; 5];
    hdr[0] = tag;
    hdr[1..5].copy_from_slice(&len.to_be_bytes());
    writer.write_all(&hdr)?;
    writer.write_all(payload)?;
    writer.flush()
}

/// As [`write_frame`], on a stream whose writes time out: each time one has waited that
/// long, `give_up` is asked, and saying yes abandons the frame. Returns whether the whole
/// frame went out. After `false` the stream may hold part of a frame and takes no more.
pub(super) fn write_frame_until(
    writer: &mut impl Write,
    tag: u8,
    payload: &[u8],
    give_up: &mut dyn FnMut() -> bool,
) -> bool {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};

    let Ok(len) = u32::try_from(payload.len()) else {
        return false;
    };
    let mut header = [0u8; 5];
    header[0] = tag;
    header[1..5].copy_from_slice(&len.to_be_bytes());
    for mut part in [&header[..], payload] {
        while !part.is_empty() {
            match writer.write(part) {
                Ok(0) => return false,
                Ok(written) => part = &part[written..],
                Err(err) if matches!(err.kind(), WouldBlock | TimedOut | Interrupted) => {
                    if give_up() {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
    writer.flush().is_ok()
}

pub(super) fn read_frame(reader: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut hdr = [0u8; 5];
    reader.read_exact(&mut hdr)?;
    let tag = hdr[0];
    let len = u32::from_be_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "daemon frame exceeds MAX_FRAME_BYTES",
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok((tag, buf))
}

/// A length or count as the 4 bytes the wire carries. Every frame is far below 4 GiB.
pub(super) fn wire_len(len: usize) -> [u8; 4] {
    u32::try_from(len)
        .expect("invariant: a wire field is far below 4 GiB")
        .to_be_bytes()
}

pub(super) fn put_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&wire_len(b.len()));
    out.extend_from_slice(b);
}

pub(super) fn get_u16(buf: &[u8], cur: &mut usize) -> Option<u16> {
    let s = buf.get(*cur..cur.checked_add(2)?)?;
    *cur += 2;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

pub(super) fn get_u32(buf: &[u8], cur: &mut usize) -> Option<u32> {
    let s = buf.get(*cur..cur.checked_add(4)?)?;
    *cur += 4;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

pub(super) fn get_u64(buf: &[u8], cur: &mut usize) -> Option<u64> {
    let s = buf.get(*cur..cur.checked_add(8)?)?;
    *cur += 8;
    Some(u64::from_be_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn get_bytes<'a>(buf: &'a [u8], cur: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(get_u32(buf, cur)?).ok()?;
    let s = buf.get(*cur..cur.checked_add(len)?)?;
    *cur += len;
    Some(s)
}

pub(super) fn get_str(buf: &[u8], cur: &mut usize) -> Option<String> {
    std::str::from_utf8(get_bytes(buf, cur)?)
        .ok()
        .map(str::to_owned)
}

pub(super) fn encode_ready(
    id: u64,
    shell_pid: u32,
    fg_proc: Option<&str>,
    exited: Option<i32>,
    replay: &[u8],
) -> Vec<u8> {
    encode_ready_slices(id, shell_pid, fg_proc, exited, replay, &[])
}

pub(super) fn encode_ready_slices(
    id: u64,
    shell_pid: u32,
    fg_proc: Option<&str>,
    exited: Option<i32>,
    replay_a: &[u8],
    replay_b: &[u8],
) -> Vec<u8> {
    let replay_len = replay_a.len() + replay_b.len();
    let mut out = Vec::with_capacity(28 + replay_len);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&shell_pid.to_be_bytes());
    put_str(&mut out, fg_proc.unwrap_or(""));
    match exited {
        Some(code) => {
            out.push(1);
            out.extend_from_slice(&code.to_be_bytes());
        }
        None => out.push(0),
    }
    out.extend_from_slice(&wire_len(replay_len));
    out.extend_from_slice(replay_a);
    out.extend_from_slice(replay_b);
    out
}

pub(super) fn encode_ready_wire_frame(
    id: u64,
    shell_pid: u32,
    fg_proc: Option<&str>,
    exited: Option<i32>,
    replay_a: &[u8],
    replay_b: &[u8],
) -> Vec<u8> {
    let fg_bytes = fg_proc.unwrap_or("").as_bytes();
    let exit_bytes = if exited.is_some() { 5 } else { 1 };
    let replay_len = replay_a.len() + replay_b.len();
    let body_len = 8 + 4 + 4 + fg_bytes.len() + exit_bytes + 4 + replay_len;
    let mut frame = Vec::with_capacity(5 + body_len);
    frame.push(TAG_READY);
    frame.extend_from_slice(&wire_len(body_len));
    frame.extend_from_slice(&id.to_be_bytes());
    frame.extend_from_slice(&shell_pid.to_be_bytes());
    put_str(&mut frame, fg_proc.unwrap_or(""));
    match exited {
        Some(code) => {
            frame.push(1);
            frame.extend_from_slice(&code.to_be_bytes());
        }
        None => frame.push(0),
    }
    frame.extend_from_slice(&wire_len(replay_len));
    frame.extend_from_slice(replay_a);
    frame.extend_from_slice(replay_b);
    frame
}

pub(super) type DecodedReady = (u64, u32, Option<String>, Option<i32>, Vec<u8>);

pub(super) fn decode_ready(buf: &[u8]) -> Option<DecodedReady> {
    let mut cur = 0;
    let id = get_u64(buf, &mut cur)?;
    let shell_pid = get_u32(buf, &mut cur)?;
    let fg_s = get_str(buf, &mut cur)?;
    let fg_proc = (!fg_s.is_empty()).then_some(fg_s);
    let has_ex = *buf.get(cur)?;
    cur += 1;
    let exited = if has_ex != 0 {
        // The exit code was written as an `i32`'s four bytes.
        Some(i32::from_be_bytes(get_u32(buf, &mut cur)?.to_be_bytes()))
    } else {
        None
    };
    let replay = get_bytes(buf, &mut cur)?.to_vec();
    Some((id, shell_pid, fg_proc, exited, replay))
}

pub(super) fn encode_sessions(list: &[DaemonSessionInfo]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + list.len() * 18);
    out.extend_from_slice(&wire_len(list.len()));
    for item in list {
        out.extend_from_slice(&item.id.to_be_bytes());
        out.extend_from_slice(&item.shell_pid.to_be_bytes());
        out.push(u8::from(item.attached));
        match item.exited {
            Some(code) => {
                out.push(1);
                out.extend_from_slice(&code.to_be_bytes());
            }
            None => out.push(0),
        }
    }
    out
}

pub(super) fn decode_sessions(buf: &[u8]) -> Option<Vec<DaemonSessionInfo>> {
    let mut cur = 0;
    let count = usize::try_from(get_u32(buf, &mut cur)?).ok()?.min(4096);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id = get_u64(buf, &mut cur)?;
        let shell_pid = get_u32(buf, &mut cur)?;
        let attached = *buf.get(cur)? != 0;
        cur += 1;
        let has_exit = *buf.get(cur)?;
        cur += 1;
        let exited = if has_exit != 0 {
            Some(i32::from_be_bytes(get_u32(buf, &mut cur)?.to_be_bytes()))
        } else {
            None
        };
        out.push(DaemonSessionInfo {
            id,
            shell_pid,
            attached,
            exited,
        });
    }
    Some(out)
}
