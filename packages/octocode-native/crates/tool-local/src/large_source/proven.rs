//! What a match scan proves of the whole source as it passes once: the
//! digest of every byte, line-start checkpoints and the private-key block
//! state at each. The page's windows are then read from the checkpoint
//! nearest before each, not by a second pass from the file's start, so a
//! match page reads its source once plus the bytes around its windows.

mod near;
mod record;
mod wide;

pub(super) use near::Extent;
use record::split_line;
pub(super) use wide::WideLines;

use super::Streamed;
use super::edit_map::EditMap;
use super::error::ReadError;
use super::held::{InLine, SealMap, Want, WindowLines};
use super::sealed::{Edit, Recorder, outside_key_lines};
use super::stream::{seek, streamed};
use octocode_engine::stamp::SourceStamp;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::security::KeyBlockState;
use octocode_runtime_base::security::scan::ContentScan;
use std::io::Read;
use std::sync::Arc;

/// Source bytes between checkpoints: what a window may re-read before its
/// first line. Sizes the work, never the result.
pub(super) const CHECKPOINT_BYTES: u64 = 1024 * 1024;
/// Source bytes a window read takes at once.
pub(super) const READ_BYTES: usize = 64 * 1024;

/// Where a read of windows ended: the start of the line after its last, so
/// the read of the next windows of a walk over the source starts there, not
/// back at a checkpoint.
#[derive(Clone, Copy)]
pub(super) struct Resume(Checkpoint);

/// A line start a later read of the same source may begin at.
#[derive(Clone, Copy)]
struct Checkpoint {
    offset: u64,
    /// The 1-based line starting at `offset`.
    line: usize,
    /// The private-key block state over the lines before it.
    block: KeyBlockState,
}

/// A handle's length and modification time, and its [`SourceStamp`] when the
/// file has one: what the platform can show of a write that restores the time
/// (on non-Unix, the limit [`octocode_engine::stamp::cache_stamp`] documents).
type Stamp = (u64, Option<std::time::SystemTime>, Option<SourceStamp>);

fn stamp_of(meta: &std::fs::Metadata) -> Stamp {
    (meta.len(), meta.modified().ok(), SourceStamp::of(meta))
}

fn stamp(file: &std::fs::File) -> Result<Stamp, String> {
    file.metadata()
        .map(|meta| stamp_of(&meta))
        .map_err(|error| error.to_string())
}

/// The whole-source facts of one pass, fed every byte in order.
pub(super) struct Proof<'s> {
    /// The read's scanner: the pass records what it redacts ([`Recorder`]).
    scan: &'s dyn ContentScan,
    recorder: Recorder,
    /// Source bytes of each line a private-key block replaces, and the bytes of
    /// its placeholder line.
    key_lines: Vec<(std::ops::Range<usize>, usize)>,
    hasher: octocode_engine::digest::HashWriter,
    lines: WindowLines,
    line: usize,
    /// Bytes seen on the current (unterminated) line.
    pending: bool,
    offset: u64,
    next: u64,
    checkpoints: Vec<Checkpoint>,
    stamp: Stamp,
    /// The settle clock before `stamp`: a write after it cannot be told from
    /// the stamp unless the stamp is older than it by the settle window.
    started: std::time::SystemTime,
    /// Places inside long lines a later read can start from, and those lines.
    in_lines: Vec<InLine>,
    long_lines: Vec<LongLineExtent>,
    /// The lines a line page may not show whole.
    wide: WideLines,
    line_at: u64,
    next_in_line: u64,
}

/// A line longer than [`CHECKPOINT_BYTES`] that no key block replaces: its number
/// and its bytes, so a read need not reach its end to know them.
#[derive(Clone, Copy)]
struct LongLineExtent {
    line: usize,
    bytes: usize,
}

/// What one whole pass over a source holds once it ended.
pub(super) struct Pass {
    pub(super) proven: Proven,
    pub(super) lines: WindowLines,
    pub(super) total_lines: usize,
}

impl Pass {
    /// Seal the windows this pass holds: only now, with every byte seen, are
    /// the source's redactions known. `file` must still have the stamp the
    /// pass started from, so the windows hold the bytes the digest proves.
    pub(super) fn seal_windows(&mut self, file: &std::fs::File) -> Result<(), ReadError> {
        if self.lines.held.is_empty() {
            return Ok(());
        }
        if stamp(file)? != self.proven.stamp {
            return Err("the source changed while it was read; read it again".into());
        }
        self.lines.seal(&self.proven.edits())
    }
}

/// A whole source proved by one pass.
#[derive(Clone)]
pub(super) struct Proven {
    pub(super) digest: String,
    checkpoints: Vec<Checkpoint>,
    stamp: Stamp,
    pub(super) started: std::time::SystemTime,
    /// What the pass's scanner redacts, off the private-key lines.
    scanned: Arc<[Edit]>,
    /// Each line a private-key block replaces, as [`Proof`] found it.
    pub(super) key_lines: Arc<[(std::ops::Range<usize>, usize)]>,
    in_lines: Vec<InLine>,
    long_lines: Vec<LongLineExtent>,
    /// The lines a line page may not show whole.
    pub(super) wide: Arc<WideLines>,
}

impl Proven {
    /// Whether `file` still has the stamp this pass started from, and `meta`
    /// saw that same state.
    pub(super) fn unchanged(&self, file: &std::fs::File, meta: &std::fs::Metadata) -> bool {
        stamp(file).is_ok_and(|now| now == self.stamp) && stamp_of(meta) == self.stamp
    }

    /// Refuse `file` when it no longer has the stamp this pass started from:
    /// what was read of it is not the source the digest proves.
    fn same(&self, file: &std::fs::File) -> Result<(), ReadError> {
        if stamp(file)? == self.stamp {
            Ok(())
        } else {
            Err("the source changed while it was read; read it again".into())
        }
    }

    /// About how many bytes this proof holds.
    pub(super) fn weight(&self) -> usize {
        self.digest.len()
            + self.checkpoints.len() * std::mem::size_of::<Checkpoint>()
            + self.in_lines.iter().map(InLine::weight).sum::<usize>()
            + self.long_lines.len() * std::mem::size_of::<LongLineExtent>()
            + self.wide.weight()
            + self.scanned.iter().map(Edit::weight).sum::<usize>()
            + self.key_lines.len() * std::mem::size_of::<(std::ops::Range<usize>, usize)>()
    }

    /// Every edit a window of this source shows: the scanner's, off the
    /// private-key lines.
    pub(super) fn edits(&self) -> EditMap {
        EditMap(self.scanned.clone())
    }

    /// The checkpoint to skip ahead to from `line` (a line start): the
    /// nearest before the next line a window still wants, when that is past
    /// `line`; `None` while `line` is wanted.
    fn ahead(&self, wants: &[Want], line: usize) -> Option<Checkpoint> {
        let needed = wants
            .iter()
            .filter(|want| want.last >= line)
            .map(|want| want.first)
            .min()?;
        if needed <= line {
            return None;
        }
        let at = self
            .checkpoints
            .partition_point(|point| point.line <= needed);
        self.checkpoints.get(at.checked_sub(1)?).copied()
    }

    /// The last place inside `want`'s line whose bytes before it the window
    /// skips: its sealed offset placed on the line's bytes by `map`.
    fn in_line_before(&self, want: &Want, map: &SealMap) -> Option<&InLine> {
        let line_at = self
            .in_lines
            .iter()
            .find(|point| point.line == want.first)
            .map(|point| point.line_at)?;
        let from = map.keyed(line_at, want.from)?;
        let at = self.in_lines.partition_point(|point| {
            point.line < want.first
                || (point.line == want.first && point.offset - point.line_at <= from)
        });
        at.checked_sub(1)
            .and_then(|index| self.in_lines.get(index))
            .filter(|point| point.line == want.first)
    }

    /// The windows of `wants` from the proved source `file` with
    /// `total_lines` lines: each run of wanted lines is read from the
    /// checkpoint before it. The handle must still have the stamp it had when
    /// proved, so the windows hold the bytes the digest proves.
    pub(super) fn windows(
        &self,
        file: &std::fs::File,
        wants: &[Want],
        total_lines: usize,
        cancel: &impl CancellationCheck,
    ) -> Result<Vec<Streamed>, ReadError> {
        self.windows_from(file, wants, total_lines, None, cancel)
            .map(|(windows, _)| windows)
    }

    /// [`Self::windows`] from `from`, where an earlier read of windows before
    /// these ended, and where this one ended.
    pub(super) fn windows_from(
        &self,
        file: &std::fs::File,
        wants: &[Want],
        total_lines: usize,
        from: Option<Resume>,
        cancel: &impl CancellationCheck,
    ) -> Result<(Vec<Streamed>, Option<Resume>), ReadError> {
        let edits = self.edits();
        let map = SealMap {
            edits: edits.clone(),
            key_lines: self.key_lines.clone(),
        };
        let last = wants.iter().map(|want| want.last).max().unwrap_or(0);
        let mut lines = WindowLines::new(wants, KeyBlockState::default()).sealed_by(map.clone());
        let (mut line, mut at, mut pending) = (1usize, 0u64, false);
        let mut buffer = vec![0u8; READ_BYTES];
        seek(file, 0)?;
        // One window that starts in a long line: from the nearest place before its
        // bytes, and no further than it holds when that line is all it wants.
        let long_line = match wants {
            [want] => self
                .long_lines
                .iter()
                .find(|long| long.line == want.first)
                .copied(),
            _ => None,
        };
        if let (Some(_), [want]) = (long_line, wants)
            && let Some(point) = self.in_line_before(want, &map)
        {
            seek(file, point.offset as u64)?;
            lines.resume(point);
            (line, at, pending) = (point.line, point.offset as u64, true);
        } else if let Some(Resume(point)) =
            from.filter(|Resume(point)| wants.iter().all(|want| want.first >= point.line))
        {
            seek(file, point.offset)?;
            (line, at) = (point.line, point.offset);
            lines.restart(point.block, point.offset);
        }
        'read: while line <= last {
            if !pending && let Some(point) = self.ahead(wants, line).filter(|p| p.offset > at) {
                seek(file, point.offset)?;
                (line, at) = (point.line, point.offset);
                lines.restart(point.block, point.offset);
            }
            cancel.check()?;
            let read = (&mut &*file)
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            super::count_read(read);
            let mut rest = &buffer[..read];
            while !rest.is_empty() {
                let (piece, newline) = split_line(rest);
                rest = &rest[piece.len()..];
                at += piece.len() as u64;
                pending = !newline;
                lines.push(piece, line);
                if let Some(long) =
                    long_line.filter(|long| long.line == last && lines.windows_full())
                {
                    lines.close_known(long.line, long.bytes);
                    pending = false;
                    break 'read;
                }
                if newline {
                    lines.finish(line);
                    line += 1;
                    let skip = self.ahead(wants, line).is_some_and(|p| p.offset > at);
                    if line > last || skip {
                        seek(file, at)?;
                        continue 'read;
                    }
                }
            }
        }
        let ended = (!pending).then_some(Resume(Checkpoint {
            offset: at,
            line,
            block: lines.block,
        }));
        if pending {
            lines.finish(line);
        }
        self.same(file)?;
        lines.seal(&edits)?;
        Ok((streamed(lines, self, total_lines, false), ended))
    }
}
