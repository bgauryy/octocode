//! What the judge of a local search holds on the heap while it judges a file
//! whole: a file it serves as it is leaves no copy of its bytes or its text
//! behind for the allocator to keep, however often it is searched, while a
//! file it redacts is still served redacted. Every value is fake.
use super::judge;
use crate::test_heap::held_while;
use octocode_runtime_base::security::SourceLimits;
use std::io::Write;

/// A file of `lines` lines of about 500 bytes each, under the size a read
/// judges whole, with `extra` as its last line.
fn source(lines: usize, extra: &str) -> (tempfile::TempDir, std::path::PathBuf, usize) {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("corpus.txt");
    let mut file = std::io::BufWriter::new(std::fs::File::create(&path).expect("create"));
    for n in 0..lines {
        writeln!(
            file,
            "row {n:05} evidence_marker {}",
            "plain text ".repeat(43)
        )
        .expect("write");
    }
    writeln!(file, "{extra}").expect("write");
    drop(file);
    let len = usize::try_from(std::fs::metadata(&path).expect("meta").len()).expect("len");
    assert!(len as u64 <= SourceLimits::REAL.whole_source_bytes());
    (root, path, len)
}

#[test]
fn a_file_served_as_it_is_is_judged_without_a_heap_copy_of_it() {
    let (_root, path, len) = source(8192, "the end");
    let judge = judge(SourceLimits::REAL);
    // Twice: the second judgment takes the kept pass, as a repeated search does.
    for _ in 0..2 {
        let file = std::fs::File::open(&path).expect("open");
        let (served, held) = held_while(|| (judge.serve)(&path, &file, &|| false));
        assert!(served.expect("judged").is_none(), "nothing was replaced");
        // The bytes, their joined text and a judgment's own copy of it each
        // weigh the file; what is left is per-line bookkeeping.
        assert!(held < len / 2, "held {held} heap bytes judging {len}");
    }
}

#[test]
fn a_redacted_file_is_still_served_redacted() {
    let secret = format!("ghp_{}", "abcdefghijklmnopqrstuvwxyz0123456789");
    let (_root, path, _) = source(64, &format!("const key = \"{secret}\";"));
    let file = std::fs::File::open(&path).expect("open");
    let served = (judge(SourceLimits::REAL).serve)(&path, &file, &|| false)
        .expect("judged")
        .expect("the key is replaced");
    let text = String::from_utf8(served.text).expect("text");
    assert!(!text.contains(&secret));
    assert!(text.starts_with("row 00000 evidence_marker "));
    assert!(!served.written.is_empty());
}

#[test]
fn a_stopped_judge_reads_nothing() {
    let (_root, path, _) = source(16, "the end");
    let file = std::fs::File::open(&path).expect("open");
    let error = (judge(SourceLimits::REAL).serve)(&path, &file, &|| true)
        .expect_err("a stopped search ends the read");
    assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
}
