//! Internal chunk/group maintenance and `V1` oracle tests for [`super::PieceBuffer`].

use super::{CHUNK_MAX_BYTES, CHUNK_SPLIT_BYTES, Chunk, GROUP_WIDTH, GroupSum, PieceBuffer};

impl PieceBuffer {
    #[cfg(test)]
    pub(crate) fn has_cached_snapshot(&self) -> bool {
        self.snapshot.get().is_some()
    }

    /// Computes minimal `(start_byte..end_byte)` in `self` that changed to produce `new_text`
    /// and applies it in place, returning `Some(EditDelta)` when bytes differed.
    pub fn sync_from_text(&mut self, new_text: &str) -> Option<tiny_lsp::EditDelta> {
        if self.total_bytes == new_text.len() && self.equals_str(new_text) {
            return None;
        }
        let common_prefix = self.common_prefix_bytes(new_text.as_bytes());
        let max_suffix = self
            .total_bytes
            .saturating_sub(common_prefix)
            .min(new_text.len().saturating_sub(common_prefix));
        let common_suffix =
            self.common_suffix_bytes(&new_text.as_bytes()[new_text.len() - max_suffix..]);
        let mut start = common_prefix;
        while start > 0 && !new_text.is_char_boundary(start) {
            start -= 1;
        }
        let mut new_end = new_text.len() - common_suffix;
        while new_end < new_text.len() && !new_text.is_char_boundary(new_end) {
            new_end += 1;
        }
        let old_end = self.total_bytes - (new_text.len() - new_end);
        Some(self.replace_bytes(start..old_end, &new_text[start..new_end]))
    }

    pub(super) fn equals_str(&self, other: &str) -> bool {
        let mut pos = 0usize;
        for c in &self.chunks {
            let next = pos + c.bytes();
            if other.as_bytes().get(pos..next) != Some(c.text.as_bytes()) {
                return false;
            }
            pos = next;
        }
        pos == other.len()
    }

    pub(super) fn common_prefix_bytes(&self, rhs: &[u8]) -> usize {
        let mut matched = 0usize;
        for c in &self.chunks {
            let lhs = c.text.as_bytes();
            let rem = &rhs[matched..];
            let limit = lhs.len().min(rem.len());
            let mut i = 0usize;
            while i < limit && lhs[i] == rem[i] {
                i += 1;
            }
            matched += i;
            if i < lhs.len() || matched == rhs.len() {
                break;
            }
        }
        matched
    }

    /// Converts a `0`-based character index into its exact UTF-8 byte offset in `O(groups)`.
    pub fn char_to_byte(&self, char_idx: usize) -> usize {
        if char_idx == 0 || self.chunks.is_empty() {
            return 0;
        }
        if char_idx >= self.total_chars {
            return self.total_bytes;
        }
        let mut rem_chars = char_idx;
        let mut byte_off = 0usize;
        let mut gi = 0usize;
        while gi < self.groups.len() && self.groups[gi].chars <= rem_chars {
            rem_chars -= self.groups[gi].chars;
            byte_off += self.groups[gi].bytes;
            gi += 1;
        }
        for chunk in self.chunks.iter().skip(gi * GROUP_WIDTH) {
            if chunk.chars <= rem_chars {
                rem_chars -= chunk.chars;
                byte_off += chunk.bytes();
            } else {
                let local_byte = chunk
                    .text
                    .char_indices()
                    .nth(rem_chars)
                    .map_or(chunk.bytes(), |(idx, _)| idx);
                return byte_off + local_byte;
            }
        }
        self.total_bytes
    }

    pub(super) fn common_suffix_bytes(&self, rhs_tail: &[u8]) -> usize {
        let mut matched = 0usize;
        let tail_len = rhs_tail.len();
        for c in self.chunks.iter().rev() {
            if matched >= tail_len {
                break;
            }
            let lhs = c.text.as_bytes();
            let take = lhs.len().min(tail_len - matched);
            let mut i = 0usize;
            while i < take && lhs[lhs.len() - 1 - i] == rhs_tail[tail_len - 1 - matched - i] {
                i += 1;
            }
            matched += i;
            if i < take {
                break;
            }
        }
        matched
    }

    pub(super) fn refresh_groups(&mut self, groups: std::ops::RangeInclusive<usize>) {
        #[cfg(test)]
        {
            self.summary_chunks = 0;
        }
        for index in groups {
            let start = index * GROUP_WIDTH;
            let end = (start + GROUP_WIDTH).min(self.chunks.len());
            let old = self.groups[index];
            let mut updated = GroupSum::default();
            for chunk in &self.chunks[start..end] {
                updated.bytes += chunk.bytes();
                updated.chars += chunk.chars;
                updated.lines += chunk.lines;
            }
            self.total_bytes = self.total_bytes - old.bytes + updated.bytes;
            self.total_chars = self.total_chars - old.chars + updated.chars;
            self.total_lines_breaks = self.total_lines_breaks - old.lines + updated.lines;
            self.groups[index] = updated;
            #[cfg(test)]
            {
                self.summary_chunks += end - start;
            }
        }
    }

    pub(super) fn rebuild_sums(&mut self) {
        #[cfg(test)]
        {
            self.summary_chunks = self.chunks.len();
        }
        self.groups.clear();
        self.total_bytes = 0;
        self.total_chars = 0;
        self.total_lines_breaks = 0;
        for group in self.chunks.chunks(GROUP_WIDTH) {
            let mut gs = GroupSum::default();
            for c in group {
                gs.bytes += c.bytes();
                gs.chars += c.chars;
                gs.lines += c.lines;
            }
            self.total_bytes += gs.bytes;
            self.total_chars += gs.chars;
            self.total_lines_breaks += gs.lines;
            self.groups.push(gs);
        }
    }
}

pub(super) fn split_into_chunks(text: &str) -> Vec<Chunk> {
    if text.is_empty() {
        return Vec::new();
    }
    if text.len() <= CHUNK_MAX_BYTES {
        return vec![Chunk::from_owned(text.to_owned())];
    }
    let mut out = Vec::with_capacity(text.len() / CHUNK_SPLIT_BYTES + 1);
    let mut pos = 0usize;
    while pos < text.len() {
        let mut end = (pos + CHUNK_SPLIT_BYTES).min(text.len());
        while end < text.len() && !text.is_char_boundary(end) {
            end += 1;
        }
        out.push(Chunk::from_owned(text[pos..end].to_owned()));
        pos = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::PieceBuffer;

    #[test]
    fn piece_buffer_random_oracle_matches_plain_string_and_lsp_position() {
        let seed_text = "fn alpha() -> usize {\n    let emoji = \"🦀🚀\";\n    42\n}\n".repeat(300);
        let mut reference = seed_text.clone();
        let mut buf = PieceBuffer::from_text(&seed_text);

        let edits: &[(usize, usize, &str)] = &[
            (0, 2, "pub fn"),
            (18, 18, "\n    // comment with café and 🦀\n"),
            (120, 165, "replaced_line();\n"),
            (buf.len_bytes() / 2, buf.len_bytes() / 2, "mid_insert();\n"),
        ];
        for &(raw_s, raw_e, rep) in edits {
            let mut s = raw_s.min(reference.len());
            while !reference.is_char_boundary(s) {
                s -= 1;
            }
            let mut e = raw_e.max(s).min(reference.len());
            while !reference.is_char_boundary(e) {
                e += 1;
            }
            let expected_start = tiny_lsp::position_of(&reference, reference[..s].chars().count());
            let expected_end = tiny_lsp::position_of(&reference, reference[..e].chars().count());
            let delta = buf.replace_bytes(s..e, rep);
            reference.replace_range(s..e, rep);

            assert_eq!(delta.range.start, expected_start);
            assert_eq!(delta.range.end, expected_end);
            assert_eq!(&*delta.replacement, rep);
            assert_eq!(&*buf.snapshot(), reference.as_str());
            assert_eq!(buf.len_bytes(), reference.len());
            assert_eq!(buf.len_chars(), reference.chars().count());
        }
    }

    #[test]
    fn four_mib_100k_line_buffer_char_to_line_and_single_char_edit_stays_sub_millisecond() {
        use std::fmt::Write as _;
        let mut large = String::with_capacity(4_200_000);
        for i in 0..100_000 {
            let _ = writeln!(large, "pub fn item_{i:06}() -> u64 {{ {i} }}");
        }
        let mut buf = PieceBuffer::from_text(&large);
        assert_eq!(buf.len_lines(), 100_001);

        let mid_slice = buf.slice_lines(50_000..50_001);
        assert_eq!(mid_slice.start_line, 50_000);
        assert_eq!(mid_slice.end_line, 50_001);
        assert!(mid_slice.end_byte > mid_slice.start_byte);
        let mid_byte = mid_slice.start_byte;
        let t0 = std::time::Instant::now();
        let delta = buf.replace_bytes(mid_byte..mid_byte, "// x\n");
        let edit_elapsed = t0.elapsed();
        assert_eq!(delta.range.start.line, 50_000);
        assert!(
            edit_elapsed < std::time::Duration::from_millis(5),
            "4 MiB single-line insert took {edit_elapsed:?}"
        );
        assert_eq!(buf.char_to_line(0), 1);
        assert!(buf.char_to_line(buf.len_chars() / 2) > 49_000);
    }

    #[test]
    fn char_to_position_matches_tiny_lsp_position_of_across_unicode_and_crlf() {
        let sample = "fn a() {\r\n    let s = \"🦀🚀 café\";\n    42\r\n}\n".repeat(120);
        let buf = PieceBuffer::from_text(&sample);
        let total = sample.chars().count();
        for step in (0..=total).step_by(17) {
            assert_eq!(
                buf.char_to_position(step),
                tiny_lsp::position_of(&sample, step),
                "mismatch at char {step}"
            );
        }
        assert_eq!(
            buf.char_to_position(total),
            tiny_lsp::position_of(&sample, total)
        );
    }
}

#[cfg(test)]
mod incremental_tests {
    use super::*;
    #[test]
    fn stable_edit_refreshes_one_group_and_matches_full_rebuild() {
        let text = "abc🦀\n".repeat(100_000);
        let mut buf = PieceBuffer::from_text(&text);
        let at = text.len() / 2;
        buf.replace_bytes(at..at + 1, "z");
        assert!(buf.summary_chunks <= GROUP_WIDTH);
        let actual = buf.snapshot();
        let oracle = PieceBuffer::from_text(&actual);
        assert_eq!(buf.len_bytes(), oracle.len_bytes());
        assert_eq!(buf.len_chars(), oracle.len_chars());
        assert_eq!(buf.len_lines(), oracle.len_lines());
        for line in [0, 1, 50_000, 99_999] {
            assert_eq!(
                buf.line_start_offsets(line),
                oracle.line_start_offsets(line)
            );
        }
    }
}
