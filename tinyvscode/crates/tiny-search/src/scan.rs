//! Streaming SIMD line scanner with NUL binary detection and UTF-8 / UTF-16 BOM handling.
//!
//! Replaces `grep-searcher` + `encoding_rs` so the binary does not carry 142 KiB of
//! unreachable legacy CJK codepage tables while keeping ripgrep's exact whole-chunk
//! prefilter speed, NUL quit semantics, UTF-16 BOM decoding, and `16 MiB` line cap.

use std::io::{self, Read};
use std::path::Path;

use grep_matcher::Matcher as _;
use grep_regex::RegexMatcher;
use memchr::{memchr, memchr_iter, memrchr};

use crate::query::{MAX_MATCHES, Match};
use crate::shape::shape;

const CHUNK_BYTES: usize = 64 << 10;
const MAX_LINE_BYTES: usize = 16 << 20;

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

/// Scans an in-memory UTF-8 slice and appends up to `MAX_MATCHES + 1` [`Match`]es.
pub(crate) fn scan_slice(
    matcher: &RegexMatcher,
    path: &Path,
    bytes: &[u8],
    found: &mut Vec<Match>,
) -> io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if bytes.is_empty() {
        return Ok(());
    }
    let slice = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let mut line_no = 1u64;
    scan_complete_lines(matcher, path, slice, &mut line_no, found)
}

/// Streams `reader`, skipping binary files at the first NUL byte and transcoding UTF-16
/// files with a byte-order mark, appending up to `MAX_MATCHES + 1` [`Match`]es.
pub(crate) fn scan_reader(
    matcher: &RegexMatcher,
    path: &Path,
    mut reader: impl Read,
    found: &mut Vec<Match>,
) -> io::Result<()> {
    let mut raw = vec![0u8; CHUNK_BYTES];
    let first_n = read_some(&mut reader, &mut raw)?;
    if first_n == 0 {
        return Ok(());
    }
    let (enc, bom_len) = sniff_bom(&raw[..first_n]);
    match enc {
        Encoding::Utf8 => {
            scan_utf8_stream(matcher, path, reader, &mut raw, first_n, bom_len, found)
        }
        Encoding::Utf16Le | Encoding::Utf16Be => scan_utf16_stream(
            matcher, path, reader, &mut raw, first_n, bom_len, enc, found,
        ),
    }
}

fn sniff_bom(head: &[u8]) -> (Encoding, usize) {
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (Encoding::Utf8, 3)
    } else if head.starts_with(&[0xFF, 0xFE]) {
        (Encoding::Utf16Le, 2)
    } else if head.starts_with(&[0xFE, 0xFF]) {
        (Encoding::Utf16Be, 2)
    } else {
        (Encoding::Utf8, 0)
    }
}

fn read_some(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

struct LineWindow {
    buf: Vec<u8>,
    line_no: u64,
}

impl LineWindow {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(CHUNK_BYTES),
            line_no: 1,
        }
    }

    /// Feeds decoded UTF-8 bytes; returns `Ok(false)` on binary NUL, line cap, or match cap.
    fn push_chunk(
        &mut self,
        matcher: &RegexMatcher,
        path: &Path,
        chunk: &[u8],
        found: &mut Vec<Match>,
    ) -> io::Result<bool> {
        if chunk.is_empty() {
            return Ok(true);
        }
        if memchr(0, chunk).is_some() {
            return Ok(false);
        }
        if self.buf.len().saturating_add(chunk.len()) > MAX_LINE_BYTES {
            return Err(io::Error::other("line exceeds 16 MiB search buffer cap"));
        }
        self.buf.extend_from_slice(chunk);
        let Some(last_nl) = memrchr(b'\n', &self.buf) else {
            return Ok(true);
        };
        scan_complete_lines(
            matcher,
            path,
            &self.buf[..last_nl],
            &mut self.line_no,
            found,
        )?;
        self.line_no += 1;
        self.buf.drain(..=last_nl);
        Ok(found.len() <= MAX_MATCHES)
    }

    fn finish(
        &mut self,
        matcher: &RegexMatcher,
        path: &Path,
        found: &mut Vec<Match>,
    ) -> io::Result<()> {
        if !self.buf.is_empty() && found.len() <= MAX_MATCHES {
            scan_complete_lines(matcher, path, &self.buf, &mut self.line_no, found)?;
            self.buf.clear();
        }
        Ok(())
    }
}

fn scan_utf8_stream(
    matcher: &RegexMatcher,
    path: &Path,
    mut reader: impl Read,
    raw: &mut [u8],
    first_n: usize,
    bom_len: usize,
    found: &mut Vec<Match>,
) -> io::Result<()> {
    let mut win = LineWindow::new();
    if !win.push_chunk(matcher, path, &raw[bom_len..first_n], found)? {
        return Ok(());
    }
    loop {
        let n = read_some(&mut reader, raw)?;
        if n == 0 {
            break;
        }
        if !win.push_chunk(matcher, path, &raw[..n], found)? {
            return Ok(());
        }
    }
    win.finish(matcher, path, found)
}

#[expect(
    clippy::too_many_arguments,
    reason = "reuses caller's initial read buffer and BOM offset without extra allocation"
)]
fn scan_utf16_stream(
    matcher: &RegexMatcher,
    path: &Path,
    mut reader: impl Read,
    raw: &mut [u8],
    first_n: usize,
    bom_len: usize,
    enc: Encoding,
    found: &mut Vec<Match>,
) -> io::Result<()> {
    let mut win = LineWindow::new();
    let mut utf8 = String::with_capacity(CHUNK_BYTES);
    let mut odd_byte: Option<u8> = None;
    let mut high_surrogate: Option<u16> = None;

    if !decode_utf16_chunk(
        &raw[bom_len..first_n],
        enc,
        &mut odd_byte,
        &mut high_surrogate,
        &mut utf8,
    ) || !win.push_chunk(matcher, path, utf8.as_bytes(), found)?
    {
        return Ok(());
    }
    loop {
        let n = read_some(&mut reader, raw)?;
        if n == 0 {
            break;
        }
        if !decode_utf16_chunk(
            &raw[..n],
            enc,
            &mut odd_byte,
            &mut high_surrogate,
            &mut utf8,
        ) || !win.push_chunk(matcher, path, utf8.as_bytes(), found)?
        {
            return Ok(());
        }
    }
    if high_surrogate.is_some() || odd_byte.is_some() {
        let _ = win.push_chunk(matcher, path, "\u{FFFD}".as_bytes(), found)?;
    }
    win.finish(matcher, path, found)
}

/// Decodes UTF-16 code units into `out`, returning `false` if a NUL (`U+0000`) unit appears.
fn decode_utf16_chunk(
    mut bytes: &[u8],
    enc: Encoding,
    odd_byte: &mut Option<u8>,
    high_surrogate: &mut Option<u16>,
    out: &mut String,
) -> bool {
    out.clear();
    let to_u16 = |a: u8, b: u8| match enc {
        Encoding::Utf16Le | Encoding::Utf8 => u16::from_le_bytes([a, b]),
        Encoding::Utf16Be => u16::from_be_bytes([a, b]),
    };
    let mut units = Vec::with_capacity(bytes.len() / 2 + 2);
    if let Some(prev) = high_surrogate.take() {
        units.push(prev);
    }
    if let Some(prev_b) = odd_byte.take()
        && let Some((&first, rest)) = bytes.split_first()
    {
        let u = to_u16(prev_b, first);
        if u == 0 {
            return false;
        }
        units.push(u);
        bytes = rest;
    }
    let (pairs, rem) = bytes.as_chunks::<2>();
    for &[a, b] in pairs {
        let u = to_u16(a, b);
        if u == 0 {
            return false;
        }
        units.push(u);
    }
    if let &[b] = rem {
        *odd_byte = Some(b);
    }
    if let Some(&last) = units.last()
        && (0xD800..=0xDBFF).contains(&last)
    {
        *high_surrogate = units.pop();
    }
    for ch in char::decode_utf16(units) {
        out.push(ch.unwrap_or('\u{FFFD}'));
    }
    true
}

/// Finds every matching line inside `slice` (which holds complete lines separated by `\n`,
/// with the final trailing `\n` already stripped) and updates `line_no` to the last line's
/// 1-based line number.
fn scan_complete_lines(
    matcher: &RegexMatcher,
    path: &Path,
    slice: &[u8],
    line_no: &mut u64,
    found: &mut Vec<Match>,
) -> io::Result<()> {
    let mut counted_at = 0usize;
    let mut pos = 0usize;
    while pos <= slice.len() && found.len() <= MAX_MATCHES {
        let Some(m) = matcher.find_at(slice, pos).map_err(io::Error::other)? else {
            break;
        };
        let line_start = memrchr(b'\n', &slice[..m.start()]).map_or(0, |i| i + 1);
        let line_end = memchr(b'\n', &slice[m.start()..]).map_or(slice.len(), |i| m.start() + i);
        *line_no += memchr_iter(b'\n', &slice[counted_at..line_start]).count() as u64;
        counted_at = line_start;

        let line = &slice[line_start..line_end];
        let hit = matcher
            .find(line)
            .map_err(io::Error::other)?
            .map(|at| (at.start(), at.end()));
        let (text, hit) = shape(line, hit);
        found.push(Match {
            path: path.to_owned(),
            line: u32::try_from(*line_no).unwrap_or(u32::MAX),
            text,
            hit,
        });
        pos = line_end + 1;
    }
    *line_no += memchr_iter(b'\n', &slice[counted_at..]).count() as u64;
    Ok(())
}
