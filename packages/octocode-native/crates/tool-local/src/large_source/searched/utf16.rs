//! Bounded streaming UTF-16LE/BE decoder and secret judge for `> whole_source_bytes`
//! files in `localSearch`.
//!
//! Large UTF-16 files exceed the whole-file ceiling (`localFetch` refuses them
//! with `fileTooLarge`), so `localSearch` must never buffer the full file in
//! memory and must never fall back to raw unredacted search on secret-bearing
//! files. Instead, [`judge_utf16`] decodes the file in bounded chunks, tracks
//! multi-line private-key blocks across windows, judges bounded line windows
//! with overlap, and returns:
//! - [`LargeSearchJudge::Clean`] when zero lines contain secrets (so
//!   `FileSearcher` searches the raw UTF-16 file via `bom_sniffing(true)`),
//! - [`LargeSearchJudge::ChangedUtf16`] when normal-length lines contain
//!   secrets (so `OwnedPatched` / `Patched` streams decoded UTF-8 with those
//!   lines redacted and exact UTF-8 `written` ranges recorded), or
//! - [`LargeSearchJudge::Utf16Refused`] (fail closed) when a secret occurs on
//!   an oversized single line, before a decoded NUL, when the sanitizer fails,
//!   or when the accumulated redaction map exceeds the whole-source memory cap.

use super::{ChangedLines, LargeSearchJudge, judge_windows, served_line};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::security::scan::ContentScan;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::Path;

/// Raw UTF-16 bytes read per chunk: bounds heap usage to a few 64 KiB buffers.
const UTF16_READ_CHUNK: usize = 64 * 1024;

/// Maximum overlap bytes kept from the tail of the previous line window so a
/// multi-line secret straddling a window boundary is judged whole.
const MAX_OVERLAP_BYTES: usize = 4 * 1024;

/// UTF-8 encoding of U+FFFD (REPLACEMENT CHARACTER).
const REPLACEMENT_UTF8: &[u8] = "\u{FFFD}".as_bytes();

/// Recognizes a declared UTF-16 BOM: `Some(true)` for UTF-16LE (`FF FE`),
/// `Some(false)` for UTF-16BE (`FE FF`), `None` otherwise.
pub(super) fn bom_endianness(head: &[u8]) -> Option<bool> {
    if head.starts_with(&[0xFF, 0xFE]) {
        Some(true)
    } else if head.starts_with(&[0xFE, 0xFF]) {
        Some(false)
    } else {
        None
    }
}

/// Streaming UTF-16LE/BE to UTF-8 reader. Expects `raw` to already be
/// positioned right after the 2-byte UTF-16 BOM. Unpaired surrogates and a
/// trailing odd byte at EOF decode to U+FFFD, matching WHATWG UTF-16 /
/// `grep-searcher` BOM transcoding.
pub(crate) struct Utf16ToUtf8<R> {
    raw: R,
    little_endian: bool,
    raw_buf: Box<[u8]>,
    odd_byte: Option<u8>,
    high_surrogate: Option<u16>,
    eof: bool,
    out: Vec<u8>,
    taken: usize,
}

impl<R: Read> Utf16ToUtf8<R> {
    pub(crate) fn new(raw: R, little_endian: bool) -> Self {
        Self {
            raw,
            little_endian,
            raw_buf: vec![0u8; UTF16_READ_CHUNK].into_boxed_slice(),
            odd_byte: None,
            high_surrogate: None,
            eof: false,
            out: Vec::with_capacity(UTF16_READ_CHUNK),
            taken: 0,
        }
    }

    fn decode_unit(little_endian: bool, b0: u8, b1: u8) -> u16 {
        if little_endian {
            u16::from_le_bytes([b0, b1])
        } else {
            u16::from_be_bytes([b0, b1])
        }
    }

    fn push_unit(out: &mut Vec<u8>, high_surrogate: &mut Option<u16>, unit: u16) {
        if let Some(hi) = high_surrogate.take() {
            if (0xDC00..=0xDFFF).contains(&unit) {
                let code = 0x10000 + ((u32::from(hi - 0xD800) << 10) | u32::from(unit - 0xDC00));
                let ch = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
                let mut enc = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
                return;
            }
            out.extend_from_slice(REPLACEMENT_UTF8);
        }
        if let Ok(ascii) = u8::try_from(unit)
            && ascii < 0x80
        {
            out.push(ascii);
        } else if (0xD800..=0xDBFF).contains(&unit) {
            *high_surrogate = Some(unit);
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            out.extend_from_slice(REPLACEMENT_UTF8);
        } else {
            let ch = char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER);
            let mut enc = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut enc).as_bytes());
        }
    }
}

impl<R: Read> Read for Utf16ToUtf8<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.taken < self.out.len() {
                let n = buf.len().min(self.out.len() - self.taken);
                buf[..n].copy_from_slice(&self.out[self.taken..self.taken + n]);
                self.taken += n;
                return Ok(n);
            }
            if self.eof {
                return Ok(0);
            }
            self.out.clear();
            self.taken = 0;
            let read = loop {
                match self.raw.read(&mut self.raw_buf) {
                    Ok(n) => break n,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            };
            if read == 0 {
                self.eof = true;
                if self.high_surrogate.take().is_some() {
                    self.out.extend_from_slice(REPLACEMENT_UTF8);
                }
                if self.odd_byte.take().is_some() {
                    self.out.extend_from_slice(REPLACEMENT_UTF8);
                }
                continue;
            }
            // Fast-path ASCII SWAR decoder (4 UTF-16 code units = 8 bytes per
            // iteration) whenever no high surrogate is pending; falls back to
            // scalar `push_unit` for non-ASCII, surrogates, and odd-byte edges.
            self.out.reserve(read / 2 + 4);
            let mut index = 0usize;
            if let Some(first) = self.odd_byte.take() {
                let unit = Self::decode_unit(self.little_endian, first, self.raw_buf[0]);
                Self::push_unit(&mut self.out, &mut self.high_surrogate, unit);
                index = 1;
            }
            if self.little_endian {
                while index + 8 <= read {
                    if self.high_surrogate.is_none() {
                        let b0 = self.raw_buf[index];
                        let b1 = self.raw_buf[index + 1];
                        let b2 = self.raw_buf[index + 2];
                        let b3 = self.raw_buf[index + 3];
                        let b4 = self.raw_buf[index + 4];
                        let b5 = self.raw_buf[index + 5];
                        let b6 = self.raw_buf[index + 6];
                        let b7 = self.raw_buf[index + 7];
                        let word = u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]);
                        if (word & 0xFF80_FF80_FF80_FF80) == 0 {
                            self.out.extend_from_slice(&[b0, b2, b4, b6]);
                            index += 8;
                            continue;
                        }
                    }
                    for pair in 0..4usize {
                        let at = index + pair * 2;
                        let unit = u16::from_le_bytes([self.raw_buf[at], self.raw_buf[at + 1]]);
                        Self::push_unit(&mut self.out, &mut self.high_surrogate, unit);
                    }
                    index += 8;
                }
            } else {
                while index + 8 <= read {
                    if self.high_surrogate.is_none() {
                        let b0 = self.raw_buf[index];
                        let b1 = self.raw_buf[index + 1];
                        let b2 = self.raw_buf[index + 2];
                        let b3 = self.raw_buf[index + 3];
                        let b4 = self.raw_buf[index + 4];
                        let b5 = self.raw_buf[index + 5];
                        let b6 = self.raw_buf[index + 6];
                        let b7 = self.raw_buf[index + 7];
                        let word = u64::from_be_bytes([b0, b1, b2, b3, b4, b5, b6, b7]);
                        if (word & 0xFF80_FF80_FF80_FF80) == 0 {
                            self.out.extend_from_slice(&[b1, b3, b5, b7]);
                            index += 8;
                            continue;
                        }
                    }
                    for pair in 0..4usize {
                        let at = index + pair * 2;
                        let unit = u16::from_be_bytes([self.raw_buf[at], self.raw_buf[at + 1]]);
                        Self::push_unit(&mut self.out, &mut self.high_surrogate, unit);
                    }
                    index += 8;
                }
            }
            while index + 1 < read {
                let unit = Self::decode_unit(
                    self.little_endian,
                    self.raw_buf[index],
                    self.raw_buf[index + 1],
                );
                Self::push_unit(&mut self.out, &mut self.high_surrogate, unit);
                index += 2;
            }
            if index < read {
                self.odd_byte = Some(self.raw_buf[index]);
            }
        }
    }
}

/// One decoded line indexed inside the reusable [`WindowState::buf`].
struct LineMeta {
    /// 1-based line number.
    number: usize,
    /// Byte span of the original decoded line text inside `WindowState::buf`
    /// (without trailing `\r` / `\n`).
    start: usize,
    end: usize,
    /// Line text after private-key block hiding or an earlier window's
    /// redaction; `None` when identical to the slice in `WindowState::buf`.
    rewritten: Option<String>,
}

impl LineMeta {
    fn byte_len(&self) -> usize {
        self.rewritten
            .as_ref()
            .map_or(self.end.saturating_sub(self.start), String::len)
            .saturating_add(1)
    }
}

/// Reusable single-buffer line window avoiding per-line `String` allocations
/// and redundant `joined` copies on clean windows.
struct WindowState {
    buf: String,
    lines: Vec<LineMeta>,
    /// Number of leading entries in `lines` retained as overlap from the
    /// previous flushed window.
    prev_tail_len: usize,
    /// Bytes accumulated in `lines[prev_tail_len..]` since the last flush.
    win_bytes: usize,
    /// Scratch buffer used only when at least one line in the window was
    /// pre-rewritten (e.g. private-key block hiding or overlap redaction).
    joined_scratch: String,
}

impl WindowState {
    fn new(room: usize) -> Self {
        Self {
            buf: String::with_capacity(room.saturating_add(MAX_OVERLAP_BYTES)),
            lines: Vec::with_capacity(256),
            prev_tail_len: 0,
            win_bytes: 0,
            joined_scratch: String::new(),
        }
    }

    fn has_new_lines(&self) -> bool {
        self.lines.len() > self.prev_tail_len
    }

    fn clear_all(&mut self) {
        self.buf.clear();
        self.lines.clear();
        self.prev_tail_len = 0;
        self.win_bytes = 0;
    }

    fn push_raw_line(
        &mut self,
        number: usize,
        raw: &[u8],
        key_block: &mut octocode_runtime_base::security::KeyBlockState,
    ) {
        if !self.lines.is_empty() {
            self.buf.push('\n');
        }
        let start = self.buf.len();
        match simdutf8::basic::from_utf8(raw) {
            Ok(text) => self.buf.push_str(text),
            Err(_) => self.buf.push_str(&String::from_utf8_lossy(raw)),
        }
        let end = self.buf.len();
        let original = self.buf.get(start..end).unwrap_or_default();
        let rewritten = if key_block.push_line(original) {
            let hidden = octocode_runtime_base::security::hide_key_line(original);
            (hidden != original).then_some(hidden)
        } else {
            None
        };
        let meta = LineMeta {
            number,
            start,
            end,
            rewritten,
        };
        self.win_bytes = self.win_bytes.saturating_add(meta.byte_len());
        self.lines.push(meta);
    }
}

/// Accumulated redactions for a streamed UTF-16 judgment, bounded by
/// `max_changed_bytes` so an all-secrets huge file fails closed instead of
/// growing memory unbounded.
struct Utf16Accumulator {
    changed: ChangedLines,
    weight: usize,
    max_weight: usize,
}

impl Utf16Accumulator {
    fn new(max_weight: usize) -> Self {
        Self {
            changed: ChangedLines::new(),
            weight: 0,
            max_weight,
        }
    }

    /// Record a changed line, failing closed if the accumulated redaction map
    /// exceeds `max_weight`.
    fn record(&mut self, number: usize, original: &str, shown: &str) -> Result<(), String> {
        let entry = served_line(original, shown);
        let next_weight = entry.weight();
        let prev_weight = self.changed.get(&number).map_or(0, super::Shown::weight);
        self.weight = self
            .weight
            .saturating_sub(prev_weight)
            .saturating_add(next_weight);
        if self.weight > self.max_weight {
            return Err(
                "large UTF-16 file redactions exceed whole-source limit; skipped to fail closed"
                    .to_owned(),
            );
        }
        self.changed.insert(number, entry);
        Ok(())
    }
}

/// Judge the buffered lines in `window`, recording any changed lines into `acc`
/// and compacting the trailing overlap lines back to the front of `window.buf`
/// for boundary-crossing secret detection in the next window.
fn flush_window(
    window: &mut WindowState,
    acc: &mut Utf16Accumulator,
    overlap_budget: usize,
    path: &Path,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> Result<(), String> {
    if !window.has_new_lines() {
        return Ok(());
    }
    cancel.check()?;
    let total_lines = window.lines.len();
    let any_pre_rewritten = window.lines.iter().any(|line| line.rewritten.is_some());
    let scan_input: &str = if !any_pre_rewritten {
        window.buf.as_str()
    } else {
        window.joined_scratch.clear();
        for (idx, meta) in window.lines.iter().enumerate() {
            if idx > 0 {
                window.joined_scratch.push('\n');
            }
            let text = meta
                .rewritten
                .as_deref()
                .unwrap_or_else(|| window.buf.get(meta.start..meta.end).unwrap_or_default());
            window.joined_scratch.push_str(text);
        }
        window.joined_scratch.as_str()
    };
    let (redacted, was_redacted) =
        security
            .redact_source_lines(scan_input, path)
            .map_err(|(_, msg)| {
                format!("large UTF-16 file failed secret scan ({msg}); skipped to fail closed")
            })?;
    if was_redacted || any_pre_rewritten {
        let mut shown_lines = redacted.split('\n');
        let mut count = 0usize;
        for meta in &mut window.lines {
            let Some(shown) = shown_lines.next() else {
                return Err(
                    "large UTF-16 file redaction altered line count; skipped to fail closed"
                        .to_owned(),
                );
            };
            count += 1;
            let original = window.buf.get(meta.start..meta.end).unwrap_or_default();
            if shown != original {
                acc.record(meta.number, original, shown)?;
                meta.rewritten = Some(shown.to_owned());
            }
        }
        if count != total_lines || shown_lines.next().is_some() {
            return Err(
                "large UTF-16 file redaction altered line count; skipped to fail closed".to_owned(),
            );
        }
    }
    // Keep up to `overlap_budget` trailing bytes of newly added lines as
    // context for the next window, shifting them in place inside `window.buf`.
    let mut kept_bytes = 0usize;
    let mut start_keep = window.lines.len();
    while start_keep > window.prev_tail_len {
        let line_bytes = window.lines[start_keep - 1].byte_len();
        if kept_bytes + line_bytes > overlap_budget {
            break;
        }
        kept_bytes += line_bytes;
        start_keep -= 1;
    }
    if start_keep < window.lines.len() {
        let keep_byte_start = window.lines[start_keep].start;
        if keep_byte_start > 0 {
            window.buf.drain(..keep_byte_start);
        }
        window.lines.drain(..start_keep);
        for meta in &mut window.lines {
            meta.start -= keep_byte_start;
            meta.end -= keep_byte_start;
        }
        window.prev_tail_len = window.lines.len();
        window.win_bytes = 0;
    } else {
        window.clear_all();
    }
    Ok(())
}

/// Append a valid UTF-8 chunk to `out`, carrying up to 3 trailing bytes of a
/// multi-byte UTF-8 sequence split across `BufReader` buffer refills.
fn push_utf8_chunk(carry: &mut Vec<u8>, bytes: &[u8], last: bool, out: &mut String) {
    let joined;
    let slice = if carry.is_empty() {
        bytes
    } else {
        carry.extend_from_slice(bytes);
        joined = std::mem::take(carry);
        &joined[..]
    };
    match std::str::from_utf8(slice) {
        Ok(text) => out.push_str(text),
        Err(err) if err.error_len().is_none() && !last => {
            let (valid, rest) = slice.split_at(err.valid_up_to());
            if let Ok(text) = std::str::from_utf8(valid) {
                out.push_str(text);
            }
            carry.extend_from_slice(rest);
        }
        Err(_) => out.push_str(&String::from_utf8_lossy(slice)),
    }
}

/// Stream-judge one oversized UTF-16 line (`> room` bytes) in overlapping
/// windows via [`judge_windows`]. Returns `Ok((had_redaction, saw_nul))`.
fn judge_oversized_line<R: BufRead>(
    initial: Vec<u8>,
    reader: &mut R,
    key_block: &mut octocode_runtime_base::security::KeyBlockState,
    path: &Path,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> Result<(bool, bool), String> {
    let failed = |error: std::io::Error| error.to_string();
    // Classify key-block membership from the leading bytes of the line.
    let head_len = initial
        .len()
        .min(octocode_runtime_base::security::KEY_LINE_HEAD_BYTES);
    let head_slice = match std::str::from_utf8(&initial[..head_len]) {
        Ok(text) => text,
        Err(err) => std::str::from_utf8(&initial[..err.valid_up_to()]).unwrap_or_default(),
    };
    if key_block.push_line(head_slice) {
        return Ok((true, false));
    }

    let mut pending = initial;
    let mut carry = Vec::<u8>::new();
    let mut done = false;
    let mut saw_nul = false;

    let spans = judge_windows(
        |out: &mut String| {
            if !pending.is_empty() {
                let bytes = std::mem::take(&mut pending);
                push_utf8_chunk(&mut carry, &bytes, false, out);
                return Ok(true);
            }
            if done {
                return Ok(false);
            }
            let piece = reader.fill_buf().map_err(failed)?;
            if piece.is_empty() {
                done = true;
                push_utf8_chunk(&mut carry, &[], true, out);
                return Ok(false);
            }
            if let Some(pos) = memchr::memchr2(0, b'\n', piece) {
                let is_nul = piece[pos] == 0;
                let end = if !is_nul && pos > 0 && piece[pos - 1] == b'\r' {
                    pos - 1
                } else {
                    pos
                };
                push_utf8_chunk(&mut carry, &piece[..end], true, out);
                reader.consume(pos + 1);
                done = true;
                saw_nul = is_nul;
                return Ok(false);
            }
            let take = piece.len();
            push_utf8_chunk(&mut carry, piece, false, out);
            reader.consume(take);
            Ok(true)
        },
        path,
        security,
        cancel,
    )?;

    Ok((!spans.is_empty(), saw_nul))
}

/// Stream-judge a `> whole_source_bytes` UTF-16LE/BE file in bounded memory.
pub(super) fn judge_utf16(
    path: &Path,
    file: &std::fs::File,
    little_endian: bool,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> Result<LargeSearchJudge, String> {
    let failed = |error: std::io::Error| error.to_string();
    let mut handle = file;
    handle.seek(SeekFrom::Start(2)).map_err(failed)?;

    let limits = security.limits();
    let room = (limits.window / 2).max(1);
    let overlap_budget = (room / 4).clamp(1, MAX_OVERLAP_BYTES);
    let max_changed_bytes = usize::try_from(limits.whole_source_bytes()).unwrap_or(usize::MAX);

    let mut reader = std::io::BufReader::with_capacity(
        UTF16_READ_CHUNK,
        Utf16ToUtf8::new(handle, little_endian),
    );
    let mut key_block = octocode_runtime_base::security::KeyBlockState::default();
    let mut acc = Utf16Accumulator::new(max_changed_bytes);
    let mut window = WindowState::new(room);
    let mut cur = Vec::<u8>::new();
    let mut line_num = 1usize;
    let mut decoded_bytes = 0u64;
    let mut saw_nul = false;

    loop {
        cancel.check()?;
        let piece = reader.fill_buf().map_err(failed)?;
        if piece.is_empty() {
            break;
        }
        if let Some(pos) = memchr::memchr2(0, b'\n', piece) {
            let is_nul = piece[pos] == 0;
            if is_nul && decoded_bytes == 0 && pos == 0 && cur.is_empty() {
                // Decoded NUL at offset 0 (e.g. UTF-32LE BOM FF FE 00 00):
                // `grep-searcher` quits immediately at byte 0 with zero matches.
                return Ok(LargeSearchJudge::Clean);
            }
            if is_nul {
                cur.extend_from_slice(&piece[..pos]);
                reader.consume(pos + 1);
                saw_nul = true;
                break;
            }
            let entry_raw_len = if cur.is_empty() {
                let raw = &piece[..pos];
                let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
                raw.len().saturating_add(1)
            } else {
                cur.extend_from_slice(&piece[..pos]);
                if cur.ends_with(b"\r") {
                    cur.pop();
                }
                cur.len().saturating_add(1)
            };
            if window.has_new_lines()
                && window.win_bytes.saturating_add(entry_raw_len) > room
                && let Err(reason) = flush_window(
                    &mut window,
                    &mut acc,
                    overlap_budget,
                    path,
                    security,
                    cancel,
                )
            {
                return Ok(LargeSearchJudge::Utf16Refused(reason));
            }
            if cur.is_empty() {
                let raw = &piece[..pos];
                let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
                window.push_raw_line(line_num, raw, &mut key_block);
            } else {
                window.push_raw_line(line_num, &cur, &mut key_block);
                cur.clear();
            }
            decoded_bytes = decoded_bytes
                .saturating_add(octocode_engine::num::saturating_u64(pos.saturating_add(1)));
            reader.consume(pos + 1);
            line_num = line_num.saturating_add(1);
        } else {
            let take = piece.len();
            cur.extend_from_slice(piece);
            decoded_bytes =
                decoded_bytes.saturating_add(octocode_engine::num::saturating_u64(take));
            reader.consume(take);
            if cur.len() > room {
                if let Err(reason) = flush_window(
                    &mut window,
                    &mut acc,
                    overlap_budget,
                    path,
                    security,
                    cancel,
                ) {
                    return Ok(LargeSearchJudge::Utf16Refused(reason));
                }
                window.clear_all();
                let (had_secret, line_nul) = judge_oversized_line(
                    std::mem::take(&mut cur),
                    &mut reader,
                    &mut key_block,
                    path,
                    security,
                    cancel,
                )?;
                if had_secret {
                    return Ok(LargeSearchJudge::Utf16Refused(
                        "large UTF-16 file with secret on oversized line exceeds whole-source redaction limit; skipped to fail closed"
                            .to_owned(),
                    ));
                }
                line_num = line_num.saturating_add(1);
                if line_nul {
                    saw_nul = true;
                    break;
                }
            }
        }
    }

    // Handle trailing partial line (no trailing `\n`, or text immediately before
    // a decoded NUL).
    if !cur.is_empty() {
        if !saw_nul && cur.ends_with(b"\r") {
            cur.pop();
        }
        let entry_raw_len = cur.len().saturating_add(1);
        if window.has_new_lines()
            && window.win_bytes.saturating_add(entry_raw_len) > room
            && let Err(reason) = flush_window(
                &mut window,
                &mut acc,
                overlap_budget,
                path,
                security,
                cancel,
            )
        {
            return Ok(LargeSearchJudge::Utf16Refused(reason));
        }
        window.push_raw_line(line_num, &cur, &mut key_block);
        cur.clear();
    }

    if let Err(reason) = flush_window(
        &mut window,
        &mut acc,
        overlap_budget,
        path,
        security,
        cancel,
    ) {
        return Ok(LargeSearchJudge::Utf16Refused(reason));
    }

    if saw_nul {
        if !acc.changed.is_empty() {
            return Ok(LargeSearchJudge::Utf16Refused(
                "large UTF-16 file with secret before NUL exceeds whole-source redaction limit; skipped to fail closed"
                    .to_owned(),
            ));
        }
        return Ok(LargeSearchJudge::Clean);
    }

    if acc.changed.is_empty() {
        return Ok(LargeSearchJudge::Clean);
    }

    let masked_spans = acc.changed.values().fold(0u32, |total, shown| {
        total.saturating_add(shown.masked_spans())
    });
    Ok(LargeSearchJudge::ChangedUtf16 {
        changed: acc.changed,
        masked_spans,
        little_endian,
    })
}
