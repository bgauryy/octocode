//! The lines of a proved source a line page may not show whole, and where
//! the source's bytes sit in its served view.
use super::{Checkpoint, Edit, Proven};
use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
use std::ops::{Range, RangeInclusive};

/// The lines of one source that a read may page in bytes: every line longer
/// than [`MIN_BYTE_PAGE`] as served before its redactions (a private-key
/// line as its placeholder line), with that length, and the lines around
/// each redaction that shows more bytes than it hides, which may lengthen
/// its line past a page.
#[derive(Default)]
pub(in crate::large_source) struct WideLines {
    /// (line, bytes), in line order.
    lines: Vec<(usize, usize)>,
    /// (first, last) lines a lengthening redaction may sit on: those between
    /// the checkpoints around it.
    grown: Vec<(usize, usize)>,
}

impl WideLines {
    /// Take line `line` of `bytes` bytes as served before its redactions.
    pub(super) fn line(&mut self, line: usize, bytes: usize) {
        if bytes > MIN_BYTE_PAGE {
            self.lines.push((line, bytes));
        }
    }

    /// Take the source's redactions once its pass ended: those that lengthen
    /// their line, between the `checkpoints` around them.
    pub(super) fn redactions(&mut self, edits: &[Edit], checkpoints: &[Checkpoint]) {
        self.grown = edits
            .iter()
            .filter(|edit| edit.text.len() > edit.range.len())
            .map(|edit| lines_around(checkpoints, &edit.range))
            .collect();
    }

    /// Whether a read of `lines` holds a line longer than `longest` bytes as
    /// served, or one a redaction may have lengthened past it.
    pub(in crate::large_source) fn any(
        &self,
        lines: RangeInclusive<usize>,
        longest: usize,
    ) -> bool {
        let at = self.lines.partition_point(|(line, _)| line < lines.start());
        self.lines[at..]
            .iter()
            .take_while(|(line, _)| line <= lines.end())
            .any(|(_, bytes)| *bytes > longest)
            || self
                .grown
                .iter()
                .any(|(first, last)| first <= lines.end() && last >= lines.start())
    }

    /// About how many bytes this holds.
    pub(super) fn weight(&self) -> usize {
        (self.lines.len() + self.grown.len()) * std::mem::size_of::<(usize, usize)>()
    }
}

/// The lines source bytes `range` may sit on: from the line of the last
/// checkpoint at or before its start to the line before the first checkpoint
/// at or past its end (every later line when none is).
fn lines_around(checkpoints: &[Checkpoint], range: &Range<usize>) -> (usize, usize) {
    let (start, end) = (range.start as u64, range.end as u64);
    let before = checkpoints.partition_point(|point| point.offset <= start);
    let first = before
        .checked_sub(1)
        .and_then(|at| checkpoints.get(at))
        .map_or(1, |point| point.line);
    let after = checkpoints.partition_point(|point| point.offset < end);
    let last = checkpoints
        .get(after)
        .map_or(usize::MAX, |point| point.line.saturating_sub(1));
    (first, last.max(first))
}

impl Proven {
    /// The served view's byte that source byte `raw`, a line start, is: the
    /// bytes before it as a read shows them, each private-key line as its
    /// placeholder line and each redaction as the text it shows. `None` when
    /// the pass's record does not fit the source's bytes.
    pub(in crate::large_source) fn served_at(&self, raw: usize) -> Option<usize> {
        let keys = &self.key_lines[..self.key_lines.partition_point(|(line, _)| line.end <= raw)];
        let (added, removed) = keys
            .iter()
            .fold((0usize, 0usize), |(added, removed), (line, shown)| {
                (added + shown, removed + line.len())
            });
        let shift = self.edits().shift(0..raw);
        raw.checked_add(added + shift.added)?
            .checked_sub(removed + shift.removed)
    }

    /// The served view's size: every byte of the source as a read shows it.
    pub(in crate::large_source) fn served_len(&self) -> Option<usize> {
        self.served_at(octocode_engine::num::saturating_usize(self.stamp.0))
    }
}
