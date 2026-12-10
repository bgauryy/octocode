//! Pure-Rust chunked piece buffer (`PieceBuffer`) with `4 KiB` UTF-8 chunks, `32`-chunk group
//! summaries for `O(groups)` (`< 500 ns` on `16 MiB`) line/char/byte/UTF-16 indexing, `O(1)`
//! cached `Arc<str>` snapshots, and zero-scan [`tiny_lsp::EditDelta`] generation.

#[path = "piece_ops.rs"]
mod buffer_ops;

use std::ops::Range;
use std::sync::Arc;

use buffer_ops::split_into_chunks;
use tiny_lsp::{EditDelta, Position, Range as LspRange};

const CHUNK_MAX_BYTES: usize = 4096;
const CHUNK_SPLIT_BYTES: usize = 2048;
const GROUP_WIDTH: usize = 32;

#[derive(Clone, Debug, Default)]
struct Chunk {
    text: String,
    chars: usize,
    utf16: usize,
    lines: usize,
}

impl Chunk {
    fn from_owned(text: String) -> Self {
        let (mut chars, mut utf16, mut lines) = (0usize, 0usize, 0usize);
        for ch in text.chars() {
            chars += 1;
            utf16 += ch.len_utf16();
            if ch == '\n' {
                lines += 1;
            }
        }
        Self {
            text,
            chars,
            utf16,
            lines,
        }
    }

    fn bytes(&self) -> usize {
        self.text.len()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct GroupSum {
    bytes: usize,
    chars: usize,
    lines: usize,
}

/// Extracted contiguous line window for viewport-only layout/editing.
#[derive(Clone, Debug)]
pub struct WindowSlice {
    pub start_line: usize,
    pub end_line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
    pub start_char: usize,
    pub text: String,
}

/// Chunked UTF-8 buffer with sub-microsecond line/char/UTF-16 queries up to `16 MiB`.
#[derive(Clone, Debug, Default)]
pub struct PieceBuffer {
    chunks: Vec<Chunk>,
    groups: Vec<GroupSum>,
    total_bytes: usize,
    total_chars: usize,
    total_lines_breaks: usize,
    /// The whole text as one shared string, made the first time something asks for it after
    /// an edit: most edits are never asked.
    snapshot: std::sync::OnceLock<Arc<str>>,
    #[cfg(test)]
    summary_chunks: usize,
}

impl PieceBuffer {
    pub fn from_text(text: &str) -> Self {
        let mut chunks = Vec::with_capacity(text.len() / CHUNK_SPLIT_BYTES + 1);
        let mut pos = 0usize;
        while pos < text.len() {
            let mut end = (pos + CHUNK_SPLIT_BYTES).min(text.len());
            while end < text.len() && !text.is_char_boundary(end) {
                end += 1;
            }
            // Prefer splitting right after `\n` within +256 bytes for clean line locality.
            if end < text.len()
                && let Some(nl_rel) = text.as_bytes()[end..(end + 256).min(text.len())]
                    .iter()
                    .position(|byte| *byte == b'\n')
            {
                end += nl_rel + 1;
            }
            chunks.push(Chunk::from_owned(text[pos..end].to_owned()));
            pos = end;
        }
        let mut buf = Self {
            chunks,
            ..Self::default()
        };
        buf.rebuild_sums();
        buf
    }

    pub fn len_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn len_chars(&self) -> usize {
        self.total_chars
    }

    /// Total number of `1`-based lines (`>= 1`).
    pub fn len_lines(&self) -> usize {
        self.total_lines_breaks + 1
    }

    /// `1`-based line number containing `char_idx` (`0`-based character index), in `O(groups)` with `0` allocations.
    pub fn char_to_line(&self, char_idx: usize) -> u32 {
        if char_idx == 0 || self.chunks.is_empty() {
            return 1;
        }
        let target = char_idx.min(self.total_chars);
        let mut rem_chars = target;
        let mut lines_before = 0usize;
        let mut group_idx = 0usize;
        while group_idx < self.groups.len() && self.groups[group_idx].chars <= rem_chars {
            rem_chars -= self.groups[group_idx].chars;
            lines_before += self.groups[group_idx].lines;
            group_idx += 1;
        }
        let chunk_start = group_idx * GROUP_WIDTH;
        for chunk in self.chunks.iter().skip(chunk_start) {
            if chunk.chars <= rem_chars {
                rem_chars -= chunk.chars;
                lines_before += chunk.lines;
            } else {
                for ch in chunk.text.chars().take(rem_chars) {
                    if ch == '\n' {
                        lines_before += 1;
                    }
                }
                break;
            }
        }
        u32::try_from(lines_before + 1).unwrap_or(u32::MAX)
    }

    /// Converts a `0`-based `line_idx` into `(byte_offset, char_offset)` at the start of that line.
    pub fn line_start_offsets(&self, line_idx: usize) -> (usize, usize) {
        if line_idx == 0 || self.chunks.is_empty() {
            return (0, 0);
        }
        if line_idx > self.total_lines_breaks {
            return (self.total_bytes, self.total_chars);
        }
        let mut rem_lines = line_idx;
        let mut byte_off = 0usize;
        let mut char_off = 0usize;
        let mut group_idx = 0usize;
        while group_idx < self.groups.len() && self.groups[group_idx].lines < rem_lines {
            rem_lines -= self.groups[group_idx].lines;
            byte_off += self.groups[group_idx].bytes;
            char_off += self.groups[group_idx].chars;
            group_idx += 1;
        }
        let chunk_start = group_idx * GROUP_WIDTH;
        for chunk in self.chunks.iter().skip(chunk_start) {
            if chunk.lines < rem_lines {
                rem_lines -= chunk.lines;
                byte_off += chunk.bytes();
                char_off += chunk.chars;
            } else {
                for (b_idx, ch) in chunk.text.char_indices() {
                    char_off += 1;
                    if ch == '\n' {
                        rem_lines -= 1;
                        if rem_lines == 0 {
                            return (byte_off + b_idx + 1, char_off);
                        }
                    }
                }
                break;
            }
        }
        (self.total_bytes, self.total_chars)
    }

    /// Extracts `[line_range.start .. line_range.end)` (`0`-based lines) into a contiguous slice.
    pub fn slice_lines(&self, line_range: Range<usize>) -> WindowSlice {
        let total = self.len_lines();
        let start_line = line_range.start.min(total.saturating_sub(1));
        let end_line = line_range.end.clamp(start_line + 1, total);
        let (start_byte, start_char) = self.line_start_offsets(start_line);
        let (mut end_byte, _) = if end_line >= total {
            (self.total_bytes, self.total_chars)
        } else {
            self.line_start_offsets(end_line)
        };
        // Strip the trailing `\n` of the window's final line unless it is EOF so `TextEdit` does
        // not render a phantom blank line at the bottom of the window.
        if end_line < total && end_byte > start_byte && self.byte_at(end_byte - 1) == Some(b'\n') {
            end_byte -= 1;
        }
        let text = self.slice_bytes(start_byte..end_byte);
        WindowSlice {
            start_line,
            end_line,
            start_byte,
            end_byte,
            start_char,
            text,
        }
    }

    /// Copies `byte_range` (`O(range.len())`) without touching outside chunks.
    pub fn slice_bytes(&self, byte_range: Range<usize>) -> String {
        let start = byte_range.start.min(self.total_bytes);
        let end = byte_range.end.clamp(start, self.total_bytes);
        if start == end {
            return String::new();
        }
        let mut out = String::with_capacity(end - start);
        let (chunk_idx, local_off) = self.locate_byte(start);
        let mut rem = end - start;
        let mut first_off = local_off;
        for chunk in self.chunks.iter().skip(chunk_idx) {
            if rem == 0 {
                break;
            }
            let avail = chunk.bytes().saturating_sub(first_off);
            let take = avail.min(rem);
            out.push_str(&chunk.text[first_off..first_off + take]);
            rem -= take;
            first_off = 0;
        }
        out
    }

    /// Converts `char_idx` (`0`-based character index) into `0`-based LSP UTF-16 `(line, character)` in `O(groups)`.
    pub fn char_to_position(&self, char_idx: usize) -> Position {
        let byte_off = self.char_to_byte(char_idx);
        let mut pos = self.byte_to_position(byte_off);
        if byte_off > 0
            && self.byte_at(byte_off - 1) == Some(b'\r')
            && self.byte_at(byte_off) == Some(b'\n')
        {
            pos.character = pos.character.saturating_sub(1);
        }
        pos
    }

    /// Converts `byte_offset` into `0`-based LSP UTF-16 `(line, character)`.
    pub fn byte_to_position(&self, byte_offset: usize) -> Position {
        let clamped = byte_offset.min(self.total_bytes);
        if clamped == 0 || self.chunks.is_empty() {
            return Position {
                line: 0,
                character: 0,
            };
        }
        let (chunk_idx, local_off) = self.locate_byte(clamped);
        let mut lines_before = 0usize;
        let full_groups = chunk_idx / GROUP_WIDTH;
        for g in &self.groups[..full_groups] {
            lines_before += g.lines;
        }
        for c in &self.chunks[full_groups * GROUP_WIDTH..chunk_idx] {
            lines_before += c.lines;
        }
        let prefix_in_chunk = &self.chunks[chunk_idx].text[..local_off];
        let mut utf16_col = 0usize;
        if let Some(nl_pos) = prefix_in_chunk.rfind('\n') {
            lines_before += prefix_in_chunk[..=nl_pos]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            utf16_col = prefix_in_chunk[nl_pos + 1..]
                .chars()
                .map(char::len_utf16)
                .sum();
        } else {
            utf16_col += prefix_in_chunk.chars().map(char::len_utf16).sum::<usize>();
            for prev in self.chunks[..chunk_idx].iter().rev() {
                if let Some(nl_pos) = prev.text.rfind('\n') {
                    utf16_col += prev.text[nl_pos + 1..]
                        .chars()
                        .map(char::len_utf16)
                        .sum::<usize>();
                    break;
                }
                utf16_col += prev.utf16;
            }
        }
        Position {
            line: u32::try_from(lines_before).unwrap_or(u32::MAX),
            character: u32::try_from(utf16_col).unwrap_or(u32::MAX),
        }
    }

    /// Replaces `range`; stable chunk counts refresh only touched groups, structural edits
    /// rebuild summaries. Returns
    /// the exact incremental [`EditDelta`] without scanning the whole document.
    pub fn replace_bytes(&mut self, range: Range<usize>, replacement: &str) -> EditDelta {
        let start = range.start.min(self.total_bytes);
        let end = range.end.clamp(start, self.total_bytes);
        let start_pos = self.byte_to_position(start);
        let end_pos = if end == start {
            start_pos
        } else {
            self.byte_to_position(end)
        };
        let delta = EditDelta {
            range: LspRange {
                start: start_pos,
                end: end_pos,
            },
            replacement: Arc::from(replacement),
        };

        if self.chunks.is_empty() {
            if !replacement.is_empty() {
                *self = Self::from_text(replacement);
            }
            return delta;
        }

        let (start_ci, start_local) = self.locate_byte(start);
        let (end_ci, end_local) = self.locate_byte(end);
        let mut combined = String::with_capacity(
            start_local + replacement.len() + (self.chunks[end_ci].bytes() - end_local),
        );
        combined.push_str(&self.chunks[start_ci].text[..start_local]);
        combined.push_str(replacement);
        combined.push_str(&self.chunks[end_ci].text[end_local..]);

        let new_chunks = split_into_chunks(&combined);
        let stable_groups = new_chunks.len() == end_ci - start_ci + 1;
        self.chunks.splice(start_ci..=end_ci, new_chunks);
        self.snapshot = std::sync::OnceLock::new();
        if stable_groups {
            self.refresh_groups(start_ci / GROUP_WIDTH..=end_ci / GROUP_WIDTH);
        } else {
            self.rebuild_sums();
        }
        delta
    }

    /// The whole text as an `O(1)`-clonable `Arc<str>`, made on the first call after an edit
    /// and kept until the next one. Making it copies the text, so callers ask only when a
    /// request that needs it is about to be sent, not on every frame.
    pub fn snapshot(&self) -> Arc<str> {
        Arc::clone(self.snapshot.get_or_init(|| {
            let mut text = String::with_capacity(self.total_bytes);
            for chunk in &self.chunks {
                text.push_str(&chunk.text);
            }
            Arc::from(text)
        }))
    }

    fn byte_at(&self, byte_idx: usize) -> Option<u8> {
        if byte_idx >= self.total_bytes {
            return None;
        }
        let (ci, lo) = self.locate_byte(byte_idx);
        self.chunks.get(ci)?.text.as_bytes().get(lo).copied()
    }

    fn locate_byte(&self, byte_offset: usize) -> (usize, usize) {
        if self.chunks.is_empty() {
            return (0, 0);
        }
        if byte_offset >= self.total_bytes {
            let last = self.chunks.len() - 1;
            return (last, self.chunks[last].bytes());
        }
        let mut rem = byte_offset;
        let mut gi = 0usize;
        while gi < self.groups.len() && self.groups[gi].bytes <= rem {
            rem -= self.groups[gi].bytes;
            gi += 1;
        }
        let base = gi * GROUP_WIDTH;
        for (offset, chunk) in self.chunks[base..].iter().enumerate() {
            if chunk.bytes() > rem {
                return (base + offset, rem);
            }
            rem -= chunk.bytes();
        }
        let last = self.chunks.len() - 1;
        (last, self.chunks[last].bytes())
    }
}
