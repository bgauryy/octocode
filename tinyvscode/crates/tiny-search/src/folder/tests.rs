use std::cell::Cell;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use super::*;
use crate::files;
use crate::test_support::{folder, query, run};

#[test]
fn queries_match_as_ripgrep_does_and_mark_where() {
    let dir = folder();
    let root = dir.path();
    // Smart case: lower-case text matches any case. Binary files and .git are skipped;
    // hidden files are searched.
    assert_eq!(
        run(root, &query("needle")),
        [
            ".hidden:1:a hidden [needle]",
            "src/a.rs:2:let [Needle] = 1;",
            "src/deep/b b.txt:1:[needle] in a path with a space",
            "src/deep/b b.txt:2:[needle]s",
        ]
    );
    // Text with an upper-case letter is matched exactly, also as a regular expression.
    assert_eq!(
        run(root, &query("Needle")),
        ["src/a.rs:2:let [Needle] = 1;"]
    );
    let capital_regex = Query {
        regex: true,
        ..query("N[a-z]+")
    };
    assert_eq!(run(root, &capital_regex), ["src/a.rs:2:let [Needle] = 1;"]);
    let exact = Query {
        match_case: true,
        ..query("needle")
    };
    assert!(!run(root, &exact).iter().any(|line| line.contains("Needle")));
    let words = Query {
        whole_word: true,
        match_case: true,
        ..query("needle")
    };
    assert_eq!(
        run(root, &words),
        [
            ".hidden:1:a hidden [needle]",
            "src/deep/b b.txt:1:[needle] in a path with a space"
        ]
    );
    // Literal by default: the parenthesis is text, and a leading dash is plain text.
    assert_eq!(run(root, &query("alpha()")), ["src/a.rs:1:fn [alpha()] {}"]);
    assert!(run(root, &query("-nothing")).is_empty());

    let regex = Query {
        regex: true,
        ..query("needle[sz]$")
    };
    assert_eq!(run(root, &regex), ["src/deep/b b.txt:2:[needles]"]);
    let broken = Query {
        regex: true,
        ..query("(")
    };
    let err = search(root, &broken, &|| false, &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("regular expression"), "{err:#}");
}

#[test]
fn utf16_files_with_a_byte_order_mark_are_searched() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(
        "first\nwide needle\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    std::fs::write(dir.path().join("wide.txt"), bytes).unwrap();

    let mut be_bytes = vec![0xFE, 0xFF];
    be_bytes.extend(
        "header\n🦀 big-endian needle\n"
            .encode_utf16()
            .flat_map(u16::to_be_bytes),
    );
    std::fs::write(dir.path().join("wide_be.txt"), be_bytes).unwrap();

    let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
    utf8_bom.extend_from_slice(b"needle at start\r\n");
    std::fs::write(dir.path().join("bom8.txt"), utf8_bom).unwrap();

    let anchored = Query {
        regex: true,
        ..query("(?:^needle at start$)|(?:needle$)")
    };
    assert_eq!(
        run(dir.path(), &anchored),
        [
            "bom8.txt:1:[needle at start]",
            "wide.txt:2:wide [needle]",
            "wide_be.txt:2:🦀 big-endian [needle]",
        ]
    );

    // Empty-line regex `^$` matches only real empty lines, never a phantom line after trailing `\n`.
    let blank_dir = tempfile::TempDir::new().unwrap();
    std::fs::write(blank_dir.path().join("blanks.txt"), "one\n\nthree\n").unwrap();
    let empty_line = Query {
        regex: true,
        ..query("^$")
    };
    assert_eq!(run(blank_dir.path(), &empty_line), ["blanks.txt:2:[]"]);
}

#[test]
fn a_search_stops_at_the_limit_and_when_cancelled() {
    let dir = tempfile::TempDir::new().unwrap();
    // Spread over files, so the limit falls inside the matches of one of them.
    for file in 0..4 {
        let many = (0..MAX_MATCHES / 2).fold(String::new(), |mut text, n| {
            writeln!(text, "hit {n}").unwrap();
            text
        });
        std::fs::write(dir.path().join(format!("many{file}.txt")), many).unwrap();
    }
    let hit = query("hit");

    let mut count = 0;
    let summary = search(dir.path(), &hit, &|| false, &mut |batch| {
        count += batch.len();
    })
    .unwrap();
    assert_eq!((summary.matches, summary.more), (MAX_MATCHES, true));
    assert_eq!(count, MAX_MATCHES);

    // Cancelled after the first batch: later batches never arrive.
    let seen = Cell::new(0);
    let summary = search(dir.path(), &hit, &|| seen.get() > 0, &mut |batch| {
        seen.set(seen.get() + batch.len());
    })
    .unwrap();
    assert!(summary.cancelled);
    assert!(seen.get() < 2 * MAX_MATCHES);

    let summary = search(dir.path(), &Query::default(), &|| false, &mut |_| {
        panic!("no matches")
    })
    .unwrap();
    assert_eq!(summary.matches, 0);
}

#[cfg(unix)]
#[test]
fn fifos_link_loops_and_unreadable_files_neither_hang_nor_fail_a_search() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("plain.txt"), "needle\n").unwrap();
    // A pipe nobody writes to: opening it to read would block forever.
    let made = Command::new("mkfifo").arg(root.join("silent")).status();
    assert!(made.is_ok_and(|status| status.success()));
    // A link to its own folder.
    std::os::unix::fs::symlink(root, root.join("loop")).unwrap();
    // A file nobody may read.
    let locked = root.join("locked.txt");
    std::fs::write(&locked, "needle\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();

    let started = Instant::now();
    let lines = run(root, &query("needle"));
    assert!(started.elapsed() < Duration::from_secs(10));
    // The superuser can read the locked file; anyone else gets only the plain one.
    assert!(
        lines.contains(&"plain.txt:1:[needle]".to_owned()),
        "{lines:?}"
    );
    assert!(lines.len() <= 2, "{lines:?}");
    let listed = files(root).unwrap();
    assert!(listed.contains(&PathBuf::from("plain.txt")), "{listed:?}");
    assert!(!listed.contains(&PathBuf::from("silent")), "{listed:?}");
}

#[test]
fn a_silent_search_is_stopped_when_cancelled() {
    // A walk that is still going and has found nothing: the caller is asked anyway.
    let (_files, incoming) = sync_channel::<Vec<Match>>(1);
    let asked = Cell::new(0);
    let started = Instant::now();
    let summary = gather(
        &incoming,
        &|| {
            asked.set(asked.get() + 1);
            asked.get() > 3
        },
        &mut |_| panic!("no matches"),
    );
    assert!(summary.cancelled, "{summary:?}");
    assert!(started.elapsed() < 10 * BATCH_EVERY);
}

#[test]
fn cancellable_search_stops_walk_workers_and_reports_visit_counts() {
    let dir = tempfile::TempDir::new().unwrap();
    let total_files = 4_000usize;
    let body = "fn compute_value() -> usize { 42 }\n".repeat(32);
    for d in 0..40 {
        std::fs::create_dir_all(dir.path().join(format!("mod_{d:02}"))).unwrap();
    }
    for i in 0..total_files {
        let path = dir.path().join(format!("mod_{:02}/file_{i:04}.rs", i % 40));
        std::fs::write(path, format!("{body}// match_marker_{i}\n")).unwrap();
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_on_first_batch = Arc::clone(&cancel);
    let mut received = 0usize;
    let (summary, metrics) =
        search_cancellable(dir.path(), &query("match_marker_"), &cancel, &mut |batch| {
            received += batch.len();
            cancel_on_first_batch.store(true, Ordering::Release);
        })
        .unwrap();

    assert!(summary.cancelled, "{summary:?}");
    assert!(metrics.visited_before_cancel > 0, "{metrics:?}");
    assert!(
        metrics.visited_before_cancel < total_files,
        "walk did not abort early: {metrics:?}"
    );
    assert!(
        metrics.visited_after_cancel <= 4,
        "at most in-flight syscalls after cancel: {metrics:?}"
    );
    assert_eq!(metrics.remaining_workers, 0, "all walk workers joined");
    assert!(
        metrics.worker_stop_time < Duration::from_millis(250),
        "slow worker shutdown: {metrics:?}"
    );
    assert!(received > 0);
}

#[test]
fn overlays_replace_disk_before_result_limits_and_obey_filters() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../.octocode/tmp/tiny-leftovers");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let stale = dir.path().join("stale.rs");
    let fresh = dir.path().join("fresh.rs");
    let ignored = dir.path().join("ignored.txt");
    std::fs::write(&stale, "needle\n".repeat(MAX_MATCHES + 1)).unwrap();
    std::fs::write(&fresh, "no match").unwrap();
    std::fs::write(&ignored, "no match").unwrap();
    let snapshots = BTreeMap::from([
        (stale, "removed unsaved".to_owned()),
        (fresh, "unsaved needle".to_owned()),
        (ignored, "needle".to_owned()),
    ]);
    let mut q = query("needle");
    q.exclude_globs.push("+*.rs".to_owned());
    let mut matches = Vec::new();
    let summary = search_overlaid(dir.path(), &q, &snapshots, &|| false, &mut |batch| {
        matches.extend(batch);
    })
    .unwrap();
    assert_eq!(summary.matches, 1);
    assert!(!summary.more);
    assert_eq!(matches[0].path, PathBuf::from("fresh.rs"));
    assert_eq!(matches[0].text, "unsaved needle");
}
