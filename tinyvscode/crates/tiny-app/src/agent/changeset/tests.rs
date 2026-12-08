use std::process::Command;

use super::*;

#[test]
fn v6_large_snapshots_spill_to_private_disk_with_zero_inline_heap_and_survive_git_gc() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let init = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("init")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(init.status.success(), "git init failed");

    let tracker = ChangesetTracker::default();
    let payload_len = 512 * 1024;
    let mut expected_first = String::new();
    let mut expected_last = String::new();

    for i in 0..20usize {
        let header = format!("// file {i:02}\n");
        let mut body = String::with_capacity(payload_len);
        body.push_str(&header);
        body.extend(std::iter::repeat_n('x', payload_len - header.len()));
        if i == 0 {
            expected_first.clone_from(&body);
        }
        if i == 19 {
            expected_last.clone_from(&body);
        }
        tracker.record_for_path(
            "claude-code",
            root,
            &format!("src/big_{i:02}.rs"),
            Some(&body),
            true,
        );
    }

    // Aggressive `git gc --prune=now` must never evict spilled snapshots.
    let gc = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["gc", "--prune=now"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(gc.status.success(), "git gc --prune=now failed");

    assert_eq!(tracker.inline_heap_bytes(), 0);
    let cs = tracker.peek_client("claude-code").expect("tracked client");
    assert_eq!(cs.files.len(), 20);
    let spill_path = match cs.files[0].before.as_ref() {
        Some(SnapshotRef::Spill(handle)) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(handle.path())
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o600, "spilled snapshot must be 0600");
            }
            handle.path().to_path_buf()
        }
        other => panic!("expected SnapshotRef::Spill, got {other:?}"),
    };
    assert_eq!(
        cs.files[0].read_before_text().as_deref(),
        Some(expected_first.as_str())
    );
    assert_eq!(
        cs.files[19].read_before_text().as_deref(),
        Some(expected_last.as_str())
    );

    // Small files stay inline and report exact heap bytes until taken.
    let small = "fn inline_ok() {}\n";
    tracker.record_for_path("codex", root, "src/small.rs", Some(small), true);
    assert_eq!(tracker.inline_heap_bytes(), small.len());
    let small_cs = tracker.take_client("codex").expect("small client");
    assert_eq!(small_cs.files[0].read_before_text().as_deref(), Some(small));
    assert_eq!(tracker.inline_heap_bytes(), 0);

    // RAII Drop cleans up spilled files and their private snapshot directory.
    drop(cs);
    drop(tracker);
    assert!(!spill_path.exists(), "spilled file must be removed on drop");
}
