//! Where a later page of a proved source starts and ends reading: the line
//! starts the pass left in it, so a page costs the bytes around it wherever
//! in its read it sits.
use super::super::held::Want;
use super::{Proven, READ_BYTES};
use crate::large_source::error::ReadError;
use crate::large_source::stream::seek;
use octocode_engine::num::saturating_usize;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use std::io::Read;

/// The source bytes of the lines a read selects: the start of its first line
/// and the byte after its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::large_source) struct Extent {
    pub(in crate::large_source) start: usize,
    pub(in crate::large_source) end: usize,
}

/// A byte page's window cut to the line starts around it.
pub(in crate::large_source) struct Near {
    /// The window, counted from the line start before it.
    pub(in crate::large_source) want: Want,
    /// The read's served bytes before that line.
    pub(in crate::large_source) skipped: usize,
}

/// The most bytes a window's start moves on to its next whole character.
const CHARACTER: usize = char::MAX_LEN_UTF8;

impl Proven {
    /// The [`Extent`] of lines `first..=last` of `file`, this source of
    /// `total_lines` lines; `None` when it has no line `first`.
    pub(in crate::large_source) fn extent(
        &self,
        file: &std::fs::File,
        (first, last): (usize, usize),
        total_lines: usize,
        cancel: &impl CancellationCheck,
    ) -> Result<Option<Extent>, ReadError> {
        if first > total_lines {
            return Ok(None);
        }
        let start = self.line_start(file, first, cancel)?;
        let end = if last < total_lines {
            self.line_start(file, last + 1, cancel)?
        } else {
            saturating_usize(self.stamp.0)
        };
        self.same(file)?;
        Ok(Some(Extent { start, end }))
    }

    /// The source byte line `line` of `file` starts at, read on from the
    /// checkpoint before it.
    fn line_start(
        &self,
        file: &std::fs::File,
        line: usize,
        cancel: &impl CancellationCheck,
    ) -> Result<usize, ReadError> {
        let before = self.checkpoints.partition_point(|point| point.line <= line);
        let (mut here, mut at) = before
            .checked_sub(1)
            .and_then(|at| self.checkpoints.get(at))
            .map_or((1, 0), |point| (point.line, saturating_usize(point.offset)));
        if here == line {
            return Ok(at);
        }
        seek(file, at as u64)?;
        let mut buffer = vec![0u8; READ_BYTES];
        loop {
            cancel.check()?;
            let read = (&mut &*file)
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                return Err("the source changed while it was read; read it again".into());
            }
            super::super::count_read(read);
            for newline in memchr::memchr_iter(b'\n', &buffer[..read]) {
                here += 1;
                if here == line {
                    return Ok(at + newline + 1);
                }
            }
            at += read;
        }
    }

    /// `want`, a byte page's window of the lines at `extent`, from the last
    /// line start the pass kept at or before its first byte to the first one
    /// past its last: the bytes it holds are the same, and no line of the read
    /// farther off is read. `None` when the pass's record cannot place it.
    pub(in crate::large_source) fn near(&self, want: &Want, extent: Extent) -> Option<Near> {
        let edits = self.edits();
        let from = edits.keyed(&self.key_lines, extent.start, want.from)?;
        let keys = &self.key_lines[self
            .key_lines
            .partition_point(|(line, _)| line.start < extent.start)..];
        // Each key line before a line start counts as its placeholder line.
        let keyed = |at: usize| {
            keys[..keys.partition_point(|(line, _)| line.end <= at)]
                .iter()
                .fold(at - extent.start, |bytes, (line, shown)| {
                    (bytes + shown).saturating_sub(line.len())
                })
        };
        let lines = want.first + 1..want.last.saturating_add(1);
        let points = &self.checkpoints;
        let points = &points[points.partition_point(|point| point.line < lines.start)
            ..points.partition_point(|point| point.line < lines.end)];
        let offset = |point: &super::Checkpoint| saturating_usize(point.offset);
        let huge = &self.in_lines;
        let huge = &huge[huge.partition_point(|point| point.line < lines.start)
            ..huge.partition_point(|point| point.line < lines.end)];
        let after = points.partition_point(|point| keyed(offset(point)) <= from);
        let inside = huge.partition_point(|point| keyed(point.line_at) <= from);
        let reached = points[..after]
            .last()
            .map(|point| (point.line, offset(point)))
            .into_iter()
            .chain(
                huge[..inside]
                    .last()
                    .map(|point| (point.line, point.line_at)),
            )
            .max_by_key(|&(_, at)| at);
        let full = from.saturating_add(want.room).saturating_add(CHARACTER);
        let last = points
            .get(points.partition_point(|point| keyed(offset(point)) < full))
            .map_or(want.last, |point| point.line - 1);
        let (first, skipped) = match reached {
            Some((line, at)) => (line, edits.shift(extent.start..at).apply(keyed(at))?),
            None => (want.first, 0),
        };
        Some(Near {
            want: Want {
                first,
                last,
                from: want.from.checked_sub(skipped)?,
                room: want.room,
            },
            skipped,
        })
    }
}
