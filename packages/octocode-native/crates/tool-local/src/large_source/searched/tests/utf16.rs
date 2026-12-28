//! Streaming UTF-16LE/BE decoding and bounded secret judging for large files.
use super::super::{LargeSearchJudge, OwnedPatched, Utf16ToUtf8, judge_for_search};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::{ContentSecurity, SourceLimits};
use std::io::{Read, Seek, SeekFrom, Write};

fn encode_utf16(text: &str, little_endian: bool) -> Vec<u8> {
    let mut out = if little_endian {
        vec![0xFFu8, 0xFEu8]
    } else {
        vec![0xFEu8, 0xFFu8]
    };
    for unit in text.encode_utf16() {
        let pair = if little_endian {
            unit.to_le_bytes()
        } else {
            unit.to_be_bytes()
        };
        out.extend_from_slice(&pair);
    }
    out
}

/// Reader wrapper that delivers at most `step` bytes per `read` call so
/// odd-byte and surrogate-pair chunk boundaries are exercised deterministically.
struct SlowReader<'a> {
    bytes: &'a [u8],
    step: usize,
}

impl Read for SlowReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.bytes.is_empty() {
            return Ok(0);
        }
        let n = buf.len().min(self.step).min(self.bytes.len());
        buf[..n].copy_from_slice(&self.bytes[..n]);
        self.bytes = &self.bytes[n..];
        Ok(n)
    }
}

#[test]
fn utf16_to_utf8_decodes_le_be_surrogates_and_malformed_tail_across_odd_chunks() {
    let sample = "alpha\r\nemoji 😀 café 日本語\nlast";
    for little_endian in [true, false] {
        let encoded = encode_utf16(sample, little_endian);
        for step in [1usize, 3, 7, 64] {
            let mut reader = Utf16ToUtf8::new(
                SlowReader {
                    bytes: &encoded[2..],
                    step,
                },
                little_endian,
            );
            let mut decoded = String::new();
            reader.read_to_string(&mut decoded).expect("decode");
            assert_eq!(decoded, sample, "le={little_endian} step={step}");
        }
    }

    // Unpaired high surrogate + trailing odd byte both map to U+FFFD.
    let malformed = [0x00u8, 0xD8, b'A', 0x00, 0x42];
    let mut reader = Utf16ToUtf8::new(
        SlowReader {
            bytes: &malformed,
            step: 1,
        },
        true,
    );
    let mut decoded = String::new();
    reader.read_to_string(&mut decoded).expect("decode");
    assert_eq!(decoded, "\u{FFFD}A\u{FFFD}");
}

#[test]
fn judge_for_search_streams_clean_and_redacted_utf16_and_fails_closed_on_oversized_secret() {
    let limits = SourceLimits {
        whole_source: 2048,
        window: 1024,
        ..SourceLimits::REAL
    };
    let security = ContentSecurity::with_limits(limits);
    let token = format!("ghp_{}", "A1b2C3d4E5".repeat(4).get(..36).expect("token"));

    // 1. Clean large UTF-16LE and UTF-16BE files -> Clean.
    for little_endian in [true, false] {
        let body = format!("first\nneedle here\n{}", "padding line\n".repeat(200));
        let mut file = tempfile::NamedTempFile::new().expect("temp");
        file.write_all(&encode_utf16(&body, little_endian))
            .expect("write");
        file.flush().expect("flush");
        let meta = file.as_file().metadata().expect("meta");
        assert!(meta.len() > limits.whole_source_bytes());
        let outcome = judge_for_search(file.path(), file.as_file(), &meta, &security, &NeverCancel)
            .expect("judge");
        assert!(
            matches!(outcome, LargeSearchJudge::Clean),
            "clean UTF-16 (le={little_endian}) must return Clean"
        );
    }

    // 2. Large UTF-16LE with both a secret and a clean needle -> ChangedUtf16,
    //    streaming decoded UTF-8 with secret redacted and clean needle intact.
    let body = format!(
        "let token = \"{token}\";\n{}needle here\n",
        "padding line\n".repeat(200)
    );
    let mut file = tempfile::NamedTempFile::new().expect("temp");
    file.write_all(&encode_utf16(&body, true)).expect("write");
    file.flush().expect("flush");
    let meta = file.as_file().metadata().expect("meta");
    let outcome = judge_for_search(file.path(), file.as_file(), &meta, &security, &NeverCancel)
        .expect("judge");
    let LargeSearchJudge::ChangedUtf16 {
        changed,
        masked_spans,
        little_endian,
    } = outcome
    else {
        panic!("expected ChangedUtf16");
    };
    assert!(little_endian);
    assert!(masked_spans >= 1);
    let mut cloned = file.as_file().try_clone().expect("clone");
    cloned.seek(SeekFrom::Start(2)).expect("seek");
    let written = octocode_engine::types::StreamedWritten::new(masked_spans);
    let mut patched = OwnedPatched::new(
        std::io::BufReader::new(Utf16ToUtf8::new(cloned, little_endian)),
        changed,
        written.clone(),
    );
    let mut served = String::new();
    patched.read_to_string(&mut served).expect("read");
    assert!(!served.contains(&token), "secret must not appear in stream");
    assert!(served.contains("needle here"), "clean hit must survive");
    assert!(!written.within(0..served.len()).is_empty());

    // 3. Large UTF-16LE with secret on an oversized single line (> room) -> fail closed.
    let long_body = format!(
        "{} token=\"{token}\" {}",
        "x".repeat(1500),
        "y".repeat(1500)
    );
    let mut long_file = tempfile::NamedTempFile::new().expect("temp");
    long_file
        .write_all(&encode_utf16(&long_body, true))
        .expect("write");
    long_file.flush().expect("flush");
    let long_meta = long_file.as_file().metadata().expect("meta");
    let long_outcome = judge_for_search(
        long_file.path(),
        long_file.as_file(),
        &long_meta,
        &security,
        &NeverCancel,
    )
    .expect("judge");
    assert!(
        matches!(long_outcome, LargeSearchJudge::Utf16Refused(ref msg) if msg.contains("fail closed")),
        "oversized secret line in large UTF-16 must fail closed"
    );

    // 4. Large UTF-16LE with secret before a decoded NUL -> fail closed.
    let nul_body = format!(
        "let token = \"{token}\";\n{}\0{}",
        "padding line\n".repeat(120),
        "tail\n".repeat(120)
    );
    let mut nul_file = tempfile::NamedTempFile::new().expect("temp");
    nul_file
        .write_all(&encode_utf16(&nul_body, true))
        .expect("write");
    nul_file.flush().expect("flush");
    let nul_meta = nul_file.as_file().metadata().expect("meta");
    let nul_outcome = judge_for_search(
        nul_file.path(),
        nul_file.as_file(),
        &nul_meta,
        &security,
        &NeverCancel,
    )
    .expect("judge");
    assert!(
        matches!(nul_outcome, LargeSearchJudge::Utf16Refused(ref msg) if msg.contains("fail closed")),
        "secret before decoded NUL in large UTF-16 must fail closed"
    );
}
