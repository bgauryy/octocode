//! A matched line too long for a row ([`RowWindow`]): one row per window of
//! it around its hits, each stating the byte it starts at, in place of the
//! row of its whole text. The windows are the source's own text; what each
//! shows is judged with its source like every other row.
use super::long_line::line_of;
use super::{CollectSink, SpanColumns};
use crate::search::declaration;
use crate::search::text_parser::RawMatch;
use crate::types::{RowWindow, TextSearchMatch};
use grep_matcher::Matcher;

/// One window of a line: its bytes in the line's text, and the raw bytes of
/// the line its first hit covers.
struct Window {
    text: std::ops::Range<usize>,
    first_hit: std::ops::Range<usize>,
}

impl<M: Matcher> CollectSink<'_, M> {
    /// The window rows of `bytes`, one matched line at `line`: `false`, with
    /// no row kept, when the search shows its lines whole, the line is no
    /// longer than a row, it holds no enumerable hit, or its windows join
    /// into the whole line.
    pub(super) fn window_rows(
        &mut self,
        bytes: &[u8],
        line: u32,
        hidden: &[std::ops::Range<usize>],
    ) -> std::io::Result<bool> {
        let Some(RowWindow {
            longer_than,
            margin,
        }) = self.work.row_window
        else {
            return Ok(false);
        };
        let decoded = line_of(bytes);
        let text = decoded.text.as_ref();
        // One line only: a block of several (multiline mode) is shown whole.
        if text.len() <= longer_than || text.contains('\n') {
            return Ok(false);
        }
        let mut columns = SpanColumns::new(bytes, text);
        let mut windows: Vec<Window> = Vec::new();
        super::super::written::each_own(self.matcher, bytes, hidden, |found| {
            if super::past_block_end(bytes, found) {
                return true;
            }
            let start = columns.lossy(found.start()).min(text.len());
            let end = columns.lossy(found.end()).min(text.len());
            let from = text.floor_char_boundary(start.saturating_sub(margin));
            let to = text.ceil_char_boundary(end.saturating_add(margin).min(text.len()));
            match windows.last_mut() {
                Some(before) if from <= before.text.end => {
                    before.text.end = before.text.end.max(to);
                }
                _ => windows.push(Window {
                    text: from..to,
                    first_hit: found.start()..found.end(),
                }),
            }
            true
        })
        .map_err(|error| std::io::Error::other(error.to_string()))?;
        let whole = matches!(windows.as_slice(), [one] if one.text == (0..text.len()));
        if windows.is_empty() || whole {
            return Ok(false);
        }
        self.not_utf8 |= decoded.warning.is_some();
        let mut line_rank = declaration::LineRank::new(bytes);
        for window in windows {
            let hit =
                text.floor_char_boundary(columns.lossy(window.first_hit.start).min(text.len()));
            let hit_end = columns.lossy(window.first_hit.end).min(text.len());
            let match_len = crate::num::saturating_u32(hit_end.saturating_sub(hit));
            let (_, column, byte_offset) = columns.position(hit);
            let rank = line_rank.rank(window.first_hit.start);
            let window_start = Some(crate::num::saturating_u32(window.text.start));
            // Both ends sit on char boundaries (floor/ceil above).
            let value = text.get(window.text).unwrap_or_default().to_owned();
            if self.work.deferred_line {
                self.entry.prepared.push(TextSearchMatch {
                    deferred: None,
                    line,
                    first_line: line,
                    last_line: None,
                    column,
                    byte_offset,
                    match_len,
                    value_digest: TextSearchMatch::digest_of(&value),
                    value,
                    rank: Some(rank),
                    window_start,
                });
            } else {
                self.entry.raw_matches.push(RawMatch {
                    line_text: value,
                    line_number: line,
                    column,
                    byte_offset,
                    match_len,
                    rank,
                    window_start,
                });
            }
        }
        Ok(true)
    }
}
