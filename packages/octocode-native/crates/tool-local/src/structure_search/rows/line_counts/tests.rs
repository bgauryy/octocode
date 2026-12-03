use super::*;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::cancel::CancellationCheck;

/// Line counting has the walk's time budget: past the deadline no file
/// but the first is counted, and the counts are the prefix before the
/// first uncounted file (the walk is cut there); a directory is never
/// counted.
#[test]
fn line_counts_stop_at_the_deadline_as_a_prefix() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("a.rs");
    std::fs::write(&file, "x\ny\n").expect("file");
    let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
    let files = [None, Some(file.as_path()), None, Some(file.as_path())];
    let never = &octocode_runtime_base::execution::cancel::NeverCancel;
    let (counted, cut) = count_lines(&files, &paths, never, None).expect("count");
    assert_eq!(
        counted,
        [None, Some(Lines::Counted(2)), None, Some(Lines::Counted(2))]
    );
    assert_eq!(cut, None);
    // The first file is counted whatever the deadline: a cut walk
    // still advances.
    let (late, cut) = count_lines(
        &files,
        &paths,
        never,
        Some(octocode_engine::scan_budget::walk_now()),
    )
    .expect("count");
    assert_eq!(late, [None, Some(Lines::Counted(2)), None]);
    assert_eq!(cut, Some(3));
}

#[test]
fn settled_line_counts_reuse_cached_stamp_and_invalidate_on_edit() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("settled.rs");
    std::fs::write(&file, "a\nb\nc\n").expect("write");
    octocode_engine::stamp::with_settled_through(Some(std::time::SystemTime::now()), || {
        let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
        let never = &octocode_runtime_base::execution::cancel::NeverCancel;
        let before = line_count_reads(root.path());
        assert_eq!(
            line_count(&file, &paths, never).unwrap(),
            Some(Lines::Counted(3))
        );
        assert_eq!(line_count_reads(root.path()) - before, 1);

        // Repeat against unchanged settled stamp skips opening and reading the file.
        assert_eq!(
            line_count(&file, &paths, never).unwrap(),
            Some(Lines::Counted(3))
        );
        assert_eq!(line_count_reads(root.path()) - before, 1);

        // Modifying the file moves its stamp and forces a fresh read.
        std::fs::write(&file, "a\nb\nc\nd\ne\n").expect("rewrite");
        assert_eq!(
            line_count(&file, &paths, never).unwrap(),
            Some(Lines::Counted(5))
        );
        assert_eq!(line_count_reads(root.path()) - before, 2);
    });
}

/// Line counting opens files on a bounded pool: at most
/// [`FILE_OPEN_WORKERS`] at once whatever the core count, never more
/// than there are entries, and always one.
#[test]
fn line_count_workers_are_bounded() {
    assert_eq!(line_count_workers(0), 1);
    assert_eq!(line_count_workers(1), 1);
    let many = line_count_workers(10_000);
    assert!((1..=FILE_OPEN_WORKERS).contains(&many), "{many}");
}

#[test]
fn line_count_can_be_cancelled_between_bounded_reads() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Cancel(AtomicUsize);
    impl CancellationCheck for Cancel {
        fn check(&self) -> Result<(), String> {
            if self.0.fetch_add(1, Ordering::SeqCst) >= 3 {
                Err("stop line count".into())
            } else {
                Ok(())
            }
        }
    }
    let root_dir = octocode_runtime_base::test_support::Fixture::new();
    let root = root_dir.0.clone();
    std::fs::create_dir_all(&root).expect("fixture");
    let file = root.join("large.rs");
    std::fs::write(&file, "line\n".repeat(20_000)).expect("large source");
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let error =
        line_count(&file, &paths, &Cancel(AtomicUsize::new(0))).expect_err("cancel while reading");
    assert_eq!(error.code, ErrorCode::Cancelled);
    std::fs::remove_dir_all(root).expect("cleanup");
}

/// A FIFO counts as unreadable: the open neither blocks on it (no writer)
/// nor reads it.
#[cfg(unix)]
#[test]
fn a_fifo_line_count_is_unreadable_without_blocking() {
    let root = tempfile::tempdir().expect("root");
    let fifo = root.path().join("pipe.rs");
    octocode_runtime_base::test_support::make_fifo(&fifo);
    let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sent.send(line_count(
            &fifo,
            &paths,
            &octocode_runtime_base::execution::cancel::NeverCancel,
        ));
    });
    let counted = received
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the line count returned instead of blocking on the FIFO");
    assert!(
        matches!(counted, Ok(Some(Lines::Unreadable))),
        "{counted:?}"
    );
}

/// UTF-16 text has lines, as a read of it shows: counted in code units, with or
/// without a final newline, in either byte order. A NUL code unit stays binary.
#[test]
fn utf16_text_counts_its_lines() {
    let root = tempfile::tempdir().expect("root");
    let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
    let never = &octocode_runtime_base::execution::cancel::NeverCancel;
    let encode = |bom: [u8; 2], units: &[u16], big: bool| {
        let mut bytes = bom.to_vec();
        for unit in units {
            bytes.extend(if big {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            });
        }
        bytes
    };
    let text = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    for (name, bytes, expected) in [
        (
            "le.txt",
            encode([0xff, 0xfe], &text("one\ntwo\n"), false),
            Lines::Counted(2),
        ),
        (
            "be.txt",
            encode([0xfe, 0xff], &text("one\ntwo"), true),
            Lines::Counted(2),
        ),
        // U+010A and U+0A00 hold the byte 0x0A and end no line.
        (
            "wide.txt",
            encode([0xff, 0xfe], &text("\u{10a}\u{a00}\n"), false),
            Lines::Counted(1),
        ),
        (
            "nul.txt",
            encode([0xff, 0xfe], &text("a\0b\n"), false),
            Lines::Binary,
        ),
    ] {
        let file = root.path().join(name);
        std::fs::write(&file, bytes).expect("file");
        let (counted, _) =
            count_lines(&[Some(file.as_path())], &paths, never, None).expect("count");
        assert_eq!(counted, [Some(expected)], "{name}");
    }
    // Past one read buffer, where the BOM is long gone and a code unit may split.
    let long = encode([0xff, 0xfe], &text(&"line of text\n".repeat(4000)), false);
    let file = root.path().join("long.txt");
    std::fs::write(&file, long).expect("file");
    let (counted, _) = count_lines(&[Some(file.as_path())], &paths, never, None).expect("count");
    assert_eq!(counted, [Some(Lines::Counted(4000))]);
}

#[test]
fn line_count_reuses_indexed_source_lines_without_reopening_file() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("indexed.rs");
    let content = b"fn alpha() {}\nfn beta() {}\nfn gamma() {}\n";
    std::fs::write(&file, content).expect("write");

    octocode_engine::stamp::with_settled_through(Some(std::time::SystemTime::now()), || {
        let canonical = std::fs::canonicalize(&file).expect("canonical");
        let meta = std::fs::symlink_metadata(&canonical).expect("meta");
        let stamp = octocode_engine::stamp::SourceStamp::settled(
            &meta,
            octocode_engine::stamp::settle_clock(),
        )
        .expect("settled");
        octocode_engine::search::trigram_index::record_bytes(&canonical, stamp, content, None);

        let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
        let never = &octocode_runtime_base::execution::cancel::NeverCancel;
        let before = line_count_reads(root.path());
        assert_eq!(
            line_count(&file, &paths, never).expect("count"),
            Some(Lines::Counted(3))
        );
        assert_eq!(
            line_count_reads(root.path()) - before,
            0,
            "file already indexed in trigram_index must not be reopened for line counting"
        );
    });
}

#[test]
fn line_count_reuses_whole_sources_and_judged_sources_without_reopening_file() {
    let root = tempfile::tempdir().expect("root");
    let whole = root.path().join("whole.rs");
    let judged = root.path().join("judged.rs");
    let whole_bytes = b"let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\n";
    let judged_text = "pub fn one() {}\npub fn two() {}\n";
    std::fs::write(&whole, whole_bytes).expect("write whole");
    std::fs::write(&judged, judged_text).expect("write judged");

    octocode_engine::stamp::with_settled_through(Some(std::time::SystemTime::now()), || {
        let security = octocode_runtime_base::security::ContentSecurity::new();
        let digest = octocode_engine::digest::sha256_digest(whole_bytes);
        octocode_tools_shared::judged_rows::keep_whole_source(
            &digest,
            &whole,
            &security,
            octocode_tools_shared::judged_rows::WholeSource {
                lines: 4,
                redacted_text: None,
            },
        );
        let canonical_judged = std::fs::canonicalize(&judged).expect("canonical");
        let _ = octocode_tools_shared::judged_rows::judged_text_cached_at(
            judged_text,
            &canonical_judged,
            &security,
        );

        let paths = octocode_runtime_base::test_support::workspace_policy(root.path());
        let never = &octocode_runtime_base::execution::cancel::NeverCancel;
        let before = line_count_reads(root.path());
        assert_eq!(
            line_count(&whole, &paths, never).expect("whole count"),
            Some(Lines::Counted(4))
        );
        assert_eq!(
            line_count(&judged, &paths, never).expect("judged count"),
            Some(Lines::Counted(2))
        );
        assert_eq!(
            line_count_reads(root.path()) - before,
            0,
            "files present in WHOLE_SOURCES or STAMPED_JUDGED_SOURCES must incur 0 disk reads"
        );
    });
}
