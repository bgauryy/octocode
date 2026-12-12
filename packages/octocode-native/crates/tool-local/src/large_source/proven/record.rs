//! Recording whole-source facts and redaction edits during one pass.
use super::*;

impl<'s> Proof<'s> {
    /// A pass over `file`, the source at `path`, that also holds the windows of
    /// `wants` and records what `scan` redacts.
    pub(in super::super) fn new(
        file: &std::fs::File,
        path: &std::path::Path,
        wants: &[Want],
        scan: &'s dyn ContentScan,
    ) -> Result<Self, ReadError> {
        let started = octocode_engine::stamp::settle_clock();
        let held = super::super::memory()
            .reserve(0)
            .ok_or(ReadError::Refused)?;
        Ok(Self {
            scan,
            recorder: Recorder::new(path, super::super::sealed::Limits::REAL, held),
            key_lines: Vec::new(),
            hasher: octocode_engine::digest::HashWriter::default(),
            lines: WindowLines::new(wants, KeyBlockState::default()),
            line: 1,
            pending: false,
            offset: 0,
            next: CHECKPOINT_BYTES,
            checkpoints: vec![Checkpoint {
                offset: 0,
                line: 1,
                block: KeyBlockState::default(),
            }],
            stamp: stamp(file)?,
            started,
            in_lines: Vec::new(),
            long_lines: Vec::new(),
            wide: WideLines::default(),
            line_at: 0,
            next_in_line: 0,
        })
    }

    /// Take the source's next `bytes`.
    pub(in super::super) fn feed(&mut self, bytes: &[u8]) {
        self.hasher.update(bytes);
        let mut rest = bytes;
        while !rest.is_empty() {
            let (piece, newline) = split_line(rest);
            rest = &rest[piece.len()..];
            self.offset += piece.len() as u64;
            self.pending = !newline;
            self.lines.push(piece, self.line);
            if !newline
                && self.offset - self.line_at >= CHECKPOINT_BYTES
                && self.offset >= self.next_in_line
            {
                self.in_lines.push(self.lines.in_line(self.line));
                self.next_in_line = self.offset + CHECKPOINT_BYTES;
            }
            if newline {
                self.close_line();
                self.line += 1;
                if self.offset >= self.next {
                    self.checkpoints.push(Checkpoint {
                        offset: self.offset,
                        line: self.line,
                        block: self.lines.block,
                    });
                    self.next = self.offset + CHECKPOINT_BYTES;
                }
            }
        }
        // Behind the lines: the scanner judges the key lines they closed as
        // their placeholders.
        let keys = super::super::sealed::KeyLines {
            lines: &self.key_lines,
            closed: octocode_engine::num::saturating_usize(self.line_at),
        };
        self.recorder.feed(bytes, self.scan, keys);
    }

    fn close_line(&mut self) {
        let hidden = self.lines.finish(self.line);
        let bytes = self.offset - self.line_at;
        if let Some(keyed) = self.lines.replaced {
            let (from, to) = (self.line_at, self.offset);
            self.key_lines.push((
                octocode_engine::num::saturating_usize(from)
                    ..octocode_engine::num::saturating_usize(to),
                keyed,
            ));
        }
        self.wide.line(
            self.line,
            self.lines
                .replaced
                .unwrap_or(octocode_engine::num::saturating_usize(bytes)),
        );
        if bytes > CHECKPOINT_BYTES && !hidden {
            self.long_lines.push(LongLineExtent {
                line: self.line,
                bytes: octocode_engine::num::saturating_usize(bytes),
            });
        }
        self.line_at = self.offset;
    }

    /// The pass once the source ended, or the scanner's refusal of it.
    pub(in super::super) fn finish(mut self) -> Result<Pass, ReadError> {
        if self.pending {
            self.close_line();
        }
        let keys = super::super::sealed::KeyLines {
            lines: &self.key_lines,
            closed: octocode_engine::num::saturating_usize(self.offset),
        };
        let (edits, held) = self.recorder.finish(self.scan, keys)?;
        let scanned: Arc<[Edit]> = outside_key_lines(edits, &self.key_lines).into();
        drop(held);
        self.wide.redactions(&scanned, &self.checkpoints);
        Ok(Pass {
            proven: Proven {
                scanned,
                key_lines: self.key_lines.into(),
                digest: hex::encode(self.hasher.finalize()),
                checkpoints: self.checkpoints,
                stamp: self.stamp,
                started: self.started,
                in_lines: self.in_lines,
                long_lines: self.long_lines,
                wide: Arc::new(self.wide),
            },
            lines: self.lines,
            total_lines: if self.pending {
                self.line
            } else {
                self.line - 1
            },
        })
    }
}

/// The bytes of `rest` up to and including its first newline, and whether
/// there was one. `memmem` searches in memchr's own compiled code, where an
/// inlined `memchr` or a byte loop would run at this crate's optimization.
pub(super) fn split_line(rest: &[u8]) -> (&[u8], bool) {
    match memchr::memmem::find(rest, b"\n") {
        Some(index) => (&rest[..=index], true),
        None => (rest, false),
    }
}
