use super::lpt_candidate_order;
use crate::memory::{THREAD_SCRATCH_BYTES, current_thread_scratch_id, relief_calls, test_limit};
use crate::search::text_search::{TextSearchPathFilter, search_cancellable};
use crate::types::{
    JudgeHeld, SearchSort, SnapshotStep, SourceJudge, TextSearchOptions, WalkSnapshot,
};
use octocode_test_support::TmpDir;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct AllowAll;

impl TextSearchPathFilter for AllowAll {
    fn allows(&self, _: &Path, _: bool) -> bool {
        true
    }
}

#[test]
fn small_file_search_batches_do_not_call_release_freed_memory() {
    let root = TmpDir::new();
    let body = format!("{}needle\n", "a".repeat(16 * 1024));
    assert!(body.len() < THREAD_SCRATCH_BYTES);

    let mut steps = vec![SnapshotStep::Entry {
        rel_path: "".into(),
        depth: 0,
        file_type: std::fs::metadata(&root.0).ok().map(|m| m.file_type()),
    }];
    for idx in 0..8 {
        let name = format!("file_{idx}.rs");
        root.write(&name, &body);
        let file_type = std::fs::metadata(root.0.join(&name))
            .ok()
            .map(|m| m.file_type());
        steps.push(SnapshotStep::Entry {
            rel_path: name.into_boxed_str(),
            depth: 1,
            file_type,
        });
    }
    let snapshot = Arc::new(WalkSnapshot {
        root: PathBuf::from(root.path()),
        steps: steps.into_boxed_slice(),
        dirs: vec![PathBuf::from(root.path())].into_boxed_slice(),
        unreadable_ignore_files: Vec::new().into_boxed_slice(),
    });

    // Hold the global admission test lock so no concurrent large-file admission
    // test triggers whole-file drain relief during this assertion window.
    let _turn = test_limit::hold(usize::MAX / 4);
    let before = relief_calls();

    // 5-row live directory search batch over < 512 KiB files.
    for row in 0..5 {
        let opts = TextSearchOptions {
            path: root.path(),
            pattern: if row % 2 == 0 {
                "needle".to_owned()
            } else {
                "aaaa".to_owned()
            },
            ..Default::default()
        };
        let res = search_cancellable(opts, Arc::new(AllowAll), &|| false).expect("live search");
        assert_eq!(res.files.len(), 8);
    }

    // 5-row WalkSnapshot search batch over < 512 KiB files.
    for _ in 0..5 {
        let opts = TextSearchOptions {
            path: root.path(),
            pattern: "needle".to_owned(),
            walk_snapshot: Some(Arc::clone(&snapshot)),
            ..Default::default()
        };
        let res = search_cancellable(opts, Arc::new(AllowAll), &|| false).expect("snapshot search");
        assert_eq!(res.files.len(), 8);
    }

    assert_eq!(
        relief_calls() - before,
        0,
        "searches over < 512 KiB files must make 0 release_freed_memory calls"
    );
}

#[test]
fn twenty_snapshot_searches_reuse_persistent_worker_scratch() {
    let root = TmpDir::new();
    let body = format!("{}needle\n", "b".repeat(8 * 1024));
    assert!(body.len() < THREAD_SCRATCH_BYTES);

    let mut steps = vec![SnapshotStep::Entry {
        rel_path: "".into(),
        depth: 0,
        file_type: std::fs::metadata(&root.0).ok().map(|m| m.file_type()),
    }];
    for idx in 0..16 {
        let name = format!("item_{idx:02}.rs");
        root.write(&name, &body);
        let file_type = std::fs::metadata(root.0.join(&name))
            .ok()
            .map(|m| m.file_type());
        steps.push(SnapshotStep::Entry {
            rel_path: name.into_boxed_str(),
            depth: 1,
            file_type,
        });
    }
    let snapshot = Arc::new(WalkSnapshot {
        root: PathBuf::from(root.path()),
        steps: steps.into_boxed_slice(),
        dirs: vec![PathBuf::from(root.path())].into_boxed_slice(),
        unreadable_ignore_files: Vec::new().into_boxed_slice(),
    });

    let scratch_ids = Arc::new(Mutex::new(HashSet::new()));
    let recorded_ids = Arc::clone(&scratch_ids);
    let judge = SourceJudge {
        serve: Arc::new(|_, _, _| Ok(None)),
        writes: Arc::new(|_, _| false),
        held: Some(JudgeHeld {
            limit: u64::MAX,
            serve: Arc::new(|_, _| None),
            stamped: Some(Arc::new(move |_, _, _| {
                if let Some(id) = current_thread_scratch_id() {
                    recorded_ids.lock().expect("scratch_ids").insert(id);
                }
                None
            })),
            note_judged: None,
        }),
        streamed: None,
    };

    let cores = crate::cpu::host_cores();
    for call in 0..20 {
        let opts = TextSearchOptions {
            path: root.path(),
            pattern: "needle".to_owned(),
            count_masked: true,
            judge: Some(judge.clone()),
            walk_snapshot: Some(Arc::clone(&snapshot)),
            ..Default::default()
        };
        let res = search_cancellable(opts, Arc::new(AllowAll), &|| false)
            .unwrap_or_else(|err| panic!("call {call}: {err}"));
        assert_eq!(res.files.len(), 16);
    }
    let distinct = scratch_ids.lock().expect("scratch_ids").len();
    assert!(
        distinct >= 1 && distinct <= cores,
        "20 snapshot searches used {distinct} THREAD_SCRATCH regions (expected 1..={cores})"
    );
}

#[test]
fn lpt_schedules_tail_large_file_in_first_wave_and_preserves_exact_walk_order() {
    let root = TmpDir::new();
    let tiny = format!("{}needle_hit\n", "x".repeat(1013));
    assert_eq!(tiny.len(), 1024);
    let huge = format!("{}needle_hit\n", "y".repeat(4 * 1024 * 1024 - 11));
    assert_eq!(huge.len(), 4 * 1024 * 1024);

    let mut steps = vec![SnapshotStep::Entry {
        rel_path: "".into(),
        depth: 0,
        file_type: std::fs::metadata(&root.0).ok().map(|m| m.file_type()),
    }];
    let mut expected_paths = Vec::with_capacity(501);
    let mut candidates = Vec::with_capacity(501);
    for idx in 0..500 {
        let name = format!("f_{idx:03}.rs");
        root.write(&name, &tiny);
        let full = root.0.join(&name);
        let file_type = std::fs::metadata(&full).ok().map(|m| m.file_type());
        expected_paths.push(full.to_string_lossy().into_owned());
        candidates.push(full);
        steps.push(SnapshotStep::Entry {
            rel_path: name.into_boxed_str(),
            depth: 1,
            file_type,
        });
    }
    let tail_name = "z_tail_huge.rs";
    root.write(tail_name, &huge);
    let tail_full = root.0.join(tail_name);
    let tail_type = std::fs::metadata(&tail_full).ok().map(|m| m.file_type());
    expected_paths.push(tail_full.to_string_lossy().into_owned());
    candidates.push(tail_full.clone());
    steps.push(SnapshotStep::Entry {
        rel_path: tail_name.into(),
        depth: 1,
        file_type: tail_type,
    });

    // Direct LPT order invariant across worker counts (including `w > cores`
    // where `run_parallel` caps actual workers below `w`): the 4 MiB tail
    // candidate is scheduled at dispatch slot 0, while all 500 equal-sized
    // 1 KiB candidates retain exact walk order 0..500.
    for w in [2, 4, 8, 16, 64] {
        let order = lpt_candidate_order(&candidates, w);
        assert_eq!(order[0], 500);
        assert_eq!(&order[1..], &(0..500).collect::<Vec<_>>()[..]);
    }

    let snapshot = Arc::new(WalkSnapshot {
        root: PathBuf::from(root.path()),
        steps: steps.into_boxed_slice(),
        dirs: vec![PathBuf::from(root.path())].into_boxed_slice(),
        unreadable_ignore_files: Vec::new().into_boxed_slice(),
    });

    let started = Arc::new(Mutex::new(Vec::<(std::thread::ThreadId, PathBuf)>::new()));
    let recorded = Arc::clone(&started);
    let judge = SourceJudge {
        serve: Arc::new(|_, _, _| Ok(None)),
        writes: Arc::new(|_, _| false),
        held: Some(JudgeHeld {
            limit: u64::MAX,
            serve: Arc::new(|_, _| None),
            stamped: Some(Arc::new(move |path, _, _| {
                recorded
                    .lock()
                    .expect("started")
                    .push((std::thread::current().id(), path.to_path_buf()));
                None
            })),
            note_judged: None,
        }),
        streamed: None,
    };

    let workers = crate::cpu::host().share().max(1);
    let traversal = search_cancellable(
        TextSearchOptions {
            path: root.path(),
            pattern: "needle_hit".to_owned(),
            sort: SearchSort::Traversal,
            count_masked: true,
            judge: Some(judge),
            walk_snapshot: Some(Arc::clone(&snapshot)),
            ..Default::default()
        },
        Arc::new(AllowAll),
        &|| false,
    )
    .expect("lpt traversal search");

    if workers > 1 {
        // Scheduler-invariant wave-1 proof: whichever worker thread claimed
        // dispatch slot 0 (`tail_full`) must have searched `tail_full` as the
        // very first file on that worker thread, even if sibling workers
        // completed dozens of 1 KiB files before the 4 MiB read finished.
        let launch_order = started.lock().expect("started");
        let &(tail_tid, _) = launch_order
            .iter()
            .find(|(_, path)| path == &tail_full)
            .expect("tail file searched");
        let first_on_tail_worker = launch_order
            .iter()
            .find(|(tid, _)| *tid == tail_tid)
            .map(|(_, path)| path)
            .expect("worker entry");
        assert_eq!(
            first_on_tail_worker, &tail_full,
            "4 MiB tail file at LPT slot 0 must be the first file searched by its worker thread"
        );
    }

    let got_paths: Vec<String> = traversal.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(got_paths, expected_paths);
    assert_eq!(traversal.stats.files_searched, Some(501));
    assert_eq!(traversal.stats.files_matched, Some(501));
    assert_eq!(traversal.stats.match_count, Some(501));

    // Compare against live non-snapshot walk to confirm byte-identical result payload.
    let live = search_cancellable(
        TextSearchOptions {
            path: root.path(),
            pattern: "needle_hit".to_owned(),
            sort: SearchSort::Path,
            ..Default::default()
        },
        Arc::new(AllowAll),
        &|| false,
    )
    .expect("live search");
    let snap_sorted = search_cancellable(
        TextSearchOptions {
            path: root.path(),
            pattern: "needle_hit".to_owned(),
            sort: SearchSort::Path,
            walk_snapshot: Some(snapshot),
            ..Default::default()
        },
        Arc::new(AllowAll),
        &|| false,
    )
    .expect("snapshot path search");
    assert_eq!(format!("{snap_sorted:?}"), format!("{live:?}"));
}

/// Every file a search reads is reported to its filter with the stamp it was
/// read at, by a live walk, a snapshot walk and a stream, files with no hit
/// too: a caller proves the scan by these stamps instead of stating each
/// file again.
#[test]
fn every_searched_file_is_reported_with_the_stamp_it_was_read_at() {
    use crate::search::text_search::{Anchor, Stream, Streaming, search_stream};
    use crate::stamp::SourceStamp;
    use std::collections::BTreeMap;
    #[derive(Default)]
    struct Stamped(Mutex<BTreeMap<PathBuf, SourceStamp>>);
    impl TextSearchPathFilter for Stamped {
        fn allows(&self, _: &Path, _: bool) -> bool {
            true
        }
        fn searched(&self, path: &Path, stamp: SourceStamp) {
            self.0
                .lock()
                .expect("lock")
                .insert(path.to_path_buf(), stamp);
        }
    }
    let root = TmpDir::new();
    let mut steps = vec![SnapshotStep::Entry {
        rel_path: "".into(),
        depth: 0,
        file_type: std::fs::metadata(&root.0).ok().map(|m| m.file_type()),
    }];
    let mut expected = BTreeMap::new();
    for idx in 0..12 {
        let name = format!("f{idx:02}.txt");
        root.write(&name, if idx % 3 == 0 { "none\n" } else { "needle\n" });
        let path = root.0.join(&name);
        let meta = std::fs::symlink_metadata(&path).expect("meta");
        expected.insert(path, SourceStamp::of(&meta).expect("stamp"));
        steps.push(SnapshotStep::Entry {
            rel_path: name.into_boxed_str(),
            depth: 1,
            file_type: Some(meta.file_type()),
        });
    }
    let snapshot = Arc::new(WalkSnapshot {
        root: PathBuf::from(root.path()),
        steps: steps.into_boxed_slice(),
        dirs: vec![PathBuf::from(root.path())].into_boxed_slice(),
        unreadable_ignore_files: Vec::new().into_boxed_slice(),
    });
    let live = TextSearchOptions {
        path: root.path(),
        pattern: "needle".to_owned(),
        ..Default::default()
    };
    let snapshotted = TextSearchOptions {
        walk_snapshot: Some(snapshot),
        ..live.clone()
    };
    for (case, opts) in [("live", &live), ("snapshot", &snapshotted)] {
        let reported = Arc::new(Stamped::default());
        search_cancellable(opts.clone(), reported.clone(), &|| false).expect("search");
        assert_eq!(*reported.0.lock().expect("lock"), expected, "{case}");
    }
    let reported = Arc::new(Stamped::default());
    let streamed = search_stream(
        TextSearchOptions {
            sort: SearchSort::Traversal,
            ..live
        },
        reported.clone(),
        &|| false,
        Stream {
            bind: String::new(),
            from: 0,
            pin: None,
            anchor: Anchor::START,
            enough: Box::new(|_| false),
            prepare: None,
        },
    )
    .expect("stream");
    assert!(matches!(streamed, Streaming::Streamed(_)));
    assert_eq!(*reported.0.lock().expect("lock"), expected, "stream");
}
