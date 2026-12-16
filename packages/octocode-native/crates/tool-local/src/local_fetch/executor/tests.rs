//! Unit tests of the read pipeline's private stages.

use super::*;
use crate::local_fetch::tests::{Paths, fetch_with, q, qj};
use octocode_contract_types::LocalFetchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::scan::Passthrough;
use octocode_runtime_base::test_support::Fixture;
use std::fs;
use std::path::PathBuf;

#[cfg(unix)]
mod open;
mod secrets;
mod size_limits;
mod streamed;
mod streamed_matches;
mod torn;

/// Read `req` under `dir` with a passthrough scan.
fn fetch(req: &LocalFetchQuery, paths: &Paths) -> LocalFetchResult {
    fetch_with(req, paths, &Passthrough)
}

/// A source in `dir` just past the whole-file ceiling, of `line(n)` lines
/// for n = 1, 2, …: its path and line count.
fn big_log(dir: &std::path::Path, line: impl Fn(usize) -> String) -> (PathBuf, usize) {
    let path = dir.join("big.log");
    let mut text = String::new();
    let mut lines = 0usize;
    while text.len() as u64 <= MAX_SOURCE_BYTES {
        lines += 1;
        text.push_str(&line(lines));
    }
    fs::write(&path, &text).expect("write");
    (path, lines)
}

/// The line `big_log` writes as line `n` unless a test names its own.
fn payload_line(n: usize) -> String {
    format!("line {n} payload payload payload payload\n")
}

#[test]
fn binary_sniff_does_not_reserve_the_whole_source() {
    let mut file = tempfile::tempfile().expect("source");
    std::io::Write::write_all(&mut file, b"\0binary").expect("binary prefix");
    file.set_len(MAX_SOURCE_BYTES).expect("source size");
    std::io::Seek::rewind(&mut file).expect("rewind");
    let (_, sample) = read_sample(file).expect("sample");
    assert_eq!(
        octocode_engine::text::sniff(&sample),
        octocode_engine::text::BinaryVerdict::Binary
    );
    assert!(
        sample.capacity() <= BINARY_SAMPLE_BYTES,
        "an immediate binary refusal must retain only its sniff, not the whole source"
    );
}

#[test]
fn five_row_batch_share_coalesces_file_read_and_content_scan_to_one() {
    struct CountingScan<'a>(&'a AtomicUsize);

    impl ContentScan for CountingScan<'_> {
        fn sanitize(
            &self,
            text: &str,
            _path: &Path,
        ) -> Result<(String, Vec<String>), (ErrorCode, String)> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok((text.replace("SECRET_TOKEN", "[REDACTED]"), Vec::new()))
        }
    }

    let dir = Fixture::new();
    let mut source = String::new();
    for line in 1..=200 {
        source.push_str(&format!("pub fn row_{line}() {{ /* SECRET_TOKEN */ }}\n"));
    }
    let shared_path = dir.0.join("shared.rs");
    fs::write(&shared_path, &source).expect("write shared.rs");
    let paths = Paths(dir.0.clone());

    let rows = [
        q(&shared_path),
        qj(
            &shared_path,
            serde_json::json!({"ranges": [{"startLine": 1, "endLine": 10}]}),
        ),
        qj(
            &shared_path,
            serde_json::json!({"ranges": [{"startLine": 25, "endLine": 40}]}),
        ),
        qj(
            &shared_path,
            serde_json::json!({"matchString": ["row_100"]}),
        ),
        q(&shared_path),
    ];
    let baseline: Vec<_> = rows
        .iter()
        .map(|row| fetch_with(row, &paths, &CountingScan(&AtomicUsize::new(0))))
        .collect();

    let scans = AtomicUsize::new(0);
    let security = CountingScan(&scans);
    let share = LocalFetchBatchShare::new();
    let barrier = std::sync::Barrier::new(rows.len());
    let batched: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = rows
            .iter()
            .map(|row| {
                let share = Arc::clone(&share);
                let paths = &paths;
                let security = &security;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    with_batch_share(&share, || fetch_with(row, paths, security))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("row worker"))
            .collect()
    });

    assert_eq!(
        share.file_reads(),
        1,
        "all 5 concurrent batch rows on shared.rs must coalesce to 1 disk read"
    );
    assert_eq!(
        scans.load(Ordering::SeqCst),
        1,
        "all 5 concurrent batch rows on shared.rs must coalesce to 1 content scan"
    );
    for (idx, (got, expected)) in batched.iter().zip(baseline.iter()).enumerate() {
        assert_eq!(got.status, expected.status, "row {idx} status");
        assert_eq!(got.content, expected.content, "row {idx} content");
        assert_eq!(got.source_sha256, expected.source_sha256, "row {idx} sha");
        assert!(
            got.content
                .as_deref()
                .is_some_and(|text| !text.contains("SECRET_TOKEN") && text.contains("[REDACTED]")),
            "row {idx} must preserve redaction: {:?}",
            got.content
        );
    }
}
