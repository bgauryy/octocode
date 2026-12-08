//! Bounded-heap streaming reader for [`ReadResult`]: validates UTF-8, hashes the exact
//! compare-and-swap revision, counts total lines, and extracts `[line .. line + limit)` in one
//! pass using a fixed `64 KiB` chunk buffer.

use std::io::Read;

use anyhow::{Context as _, Result, anyhow, bail};

use crate::socket::{FNV1A64_INIT, fnv1a64_step};
use crate::window::ReadResult;

const STREAM_CHUNK_BYTES: usize = 64 * 1024;

impl ReadResult {
    /// Streams `reader` through UTF-8 validation, revision hashing, line counting, and
    /// 1-based `[line .. line + limit)` extraction without allocating the whole file.
    pub fn from_reader<R: Read>(
        mut reader: R,
        shown: &str,
        line: Option<usize>,
        limit: Option<usize>,
        unsaved: Option<bool>,
    ) -> Result<Self> {
        let start = line.unwrap_or(1).saturating_sub(1);
        let end = limit.map(|n| start.saturating_add(n));
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES + 4];
        let mut carry = [0u8; 4];
        let mut carry_len = 0usize;

        let mut total_bytes = 0usize;
        let mut hash = FNV1A64_INIT;
        let mut newline_count = 0usize;
        let mut ends_with_newline = false;
        let mut line_idx = 0usize;
        let mut text = String::new();

        loop {
            buf[..carry_len].copy_from_slice(&carry[..carry_len]);
            let n = reader
                .read(&mut buf[carry_len..carry_len + STREAM_CHUNK_BYTES])
                .with_context(|| format!("could not read {shown}"))?;
            if n == 0 {
                if carry_len > 0 {
                    bail!("{shown} is not UTF-8 text");
                }
                break;
            }
            let filled = carry_len + n;
            let valid = match std::str::from_utf8(&buf[..filled]) {
                Ok(s) => {
                    carry_len = 0;
                    s
                }
                Err(err) => {
                    if err.error_len().is_some() {
                        bail!("{shown} is not UTF-8 text");
                    }
                    let up_to = err.valid_up_to();
                    carry_len = filled - up_to;
                    carry[..carry_len].copy_from_slice(&buf[up_to..filled]);
                    std::str::from_utf8(&buf[..up_to])
                        .map_err(|_| anyhow!("{shown} is not UTF-8 text"))?
                }
            };
            if valid.is_empty() {
                continue;
            }
            total_bytes += valid.len();
            hash = fnv1a64_step(hash, valid.as_bytes());
            if let Some(&last) = valid.as_bytes().last() {
                ends_with_newline = last == b'\n';
            }

            if end.is_some_and(|stop| line_idx >= stop) {
                let nl = byte_newlines(valid.as_bytes());
                newline_count += nl;
                line_idx += nl;
                continue;
            }
            for piece in valid.split_inclusive('\n') {
                if line_idx >= start && end.is_none_or(|stop| line_idx < stop) {
                    text.push_str(piece);
                }
                if piece.ends_with('\n') {
                    newline_count += 1;
                    line_idx += 1;
                }
            }
        }

        let total_lines = if total_bytes == 0 {
            0
        } else if ends_with_newline {
            newline_count
        } else {
            newline_count + 1
        };
        let revision = format!("{total_bytes:x}:{hash:016x}");
        Ok(Self {
            text,
            total_lines,
            unsaved,
            revision,
        })
    }
}

#[expect(
    clippy::naive_bytecount,
    reason = "intentional dependency-free byte scan over 64 KiB stream chunks"
)]
fn byte_newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use crate::window::ReadResult;

    struct TrickleReader<'a> {
        data: &'a [u8],
        step: usize,
    }

    impl Read for TrickleReader<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.data.is_empty() {
                return Ok(0);
            }
            let n = self.step.min(self.data.len()).min(out.len());
            out[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }
    }

    #[test]
    fn from_reader_matches_from_text_on_line_endings_utf8_splits_and_revisions() {
        let samples = [
            "",
            "single-no-nl",
            "single-with-nl\n",
            "alpha\r\nbeta\r\ngamma",
            " emoji 🧭 across\n🚀 boundary — café\ntail\n",
        ];
        for sample in samples {
            for step in [1usize, 2, 3, 7, 64 * 1024] {
                for (line, limit) in [
                    (None, None),
                    (Some(1), Some(1)),
                    (Some(2), Some(1)),
                    (Some(1), Some(0)),
                    (Some(10), Some(5)),
                ] {
                    let expected = ReadResult::from_text(sample, line, limit, Some(false));
                    let got = ReadResult::from_reader(
                        TrickleReader {
                            data: sample.as_bytes(),
                            step,
                        },
                        "sample.txt",
                        line,
                        limit,
                        Some(false),
                    )
                    .unwrap();
                    assert_eq!(
                        got, expected,
                        "mismatch for step={step} line={line:?} limit={limit:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn from_reader_rejects_invalid_utf8_even_past_requested_slice() {
        let mut bad = b"line1\nline2\n".to_vec();
        bad.extend_from_slice(&[0xff, 0xfe, b'\n']);
        let err =
            ReadResult::from_reader(bad.as_slice(), "corrupt.bin", Some(1), Some(1), Some(false))
                .unwrap_err();
        assert!(err.to_string().contains("not UTF-8 text"), "{err}");
    }
}
