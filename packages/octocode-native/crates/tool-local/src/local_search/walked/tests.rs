use super::*;

/// A recorder of a walk of `root` whose entries may weigh `max_weight`.
fn recorder(root: &Path, max_weight: usize) -> Recorder {
    let policy = octocode_runtime_base::test_support::workspace_policy(root);
    let walk = Arc::new(WalkAdmission::search(
        policy.clone(),
        root.to_path_buf(),
        true,
        &[],
    ));
    Recorder::new(walk, policy, root.to_path_buf(), true, max_weight)
}

/// Entries are kept up to the weight a stored scan may keep; past it
/// the recorder drops them all and the walk is marked unstorable, so a
/// large walk holds no memory proportional to its entries.
#[test]
fn a_walk_past_the_stored_weight_keeps_no_entries() {
    let dir = tempfile::tempdir().expect("fixture");
    let files = (0..20)
        .map(|index| {
            let path = dir.path().join(format!("f{index:02}.txt"));
            std::fs::write(&path, "x").expect("fixture");
            path
        })
        .collect::<Vec<_>>();
    let weight = files.iter().map(|path| path_weight(path)).sum::<usize>();
    let walk = |max_weight| {
        let recording = recorder(dir.path(), max_weight);
        for file in &files {
            assert!(recording.allows(file, false));
        }
        recording.walked()
    };
    let kept = walk(weight);
    assert_eq!(kept.entries, files);
    assert!(!kept.oversize);
    let dropped = walk(weight - 1);
    assert!(dropped.entries.is_empty());
    assert!(dropped.oversize);
    assert_eq!(
        dropped.weight(),
        dropped
            .rules
            .iter()
            .chain(&dropped.markers)
            .map(|path| path_weight(path))
            .sum::<usize>()
    );
}

/// A large repository's walk stays storable: an oversized walk stores
/// no scan, so each of its continuation pages walks the tree again.
#[test]
fn a_large_repository_walk_fits_what_a_stored_scan_may_keep() {
    let weight = Weight {
        bytes: AtomicUsize::new(0),
        max: octocode_engine::memory::MEMORY.limit(),
        oversize: AtomicBool::new(false),
    };
    let mut seen = Seen::default();
    for index in 0..100_000 {
        seen.record(
            PathBuf::from(format!(
                "/home/user/code/repository/packages/name/src/area/file-{index:06}.ts"
            )),
            &weight,
        );
    }
    assert!(!weight.oversize.load(Ordering::Relaxed));
    assert_eq!(seen.entries.len(), 100_000);
}

/// Walk threads record into their own shards: the record holds every
/// thread's entries, and the weight bound is over all of them.
#[test]
fn concurrent_walk_threads_share_one_record_and_one_weight() {
    let dir = tempfile::tempdir().expect("fixture");
    let files = (0..64)
        .map(|index| {
            let path = dir.path().join(format!("f{index:02}.txt"));
            std::fs::write(&path, "x").expect("fixture");
            path
        })
        .collect::<Vec<_>>();
    let weight = files.iter().map(|path| path_weight(path)).sum::<usize>();
    let walk = |max_weight| {
        let recording = recorder(dir.path(), max_weight);
        std::thread::scope(|scope| {
            for chunk in files.chunks(8) {
                let recording = &recording;
                scope.spawn(move || chunk.iter().all(|file| recording.allows(file, false)));
            }
        });
        recording.walked()
    };
    let kept = walk(weight);
    assert_eq!(
        kept.entries.iter().collect::<BTreeSet<_>>(),
        files.iter().collect()
    );
    assert!(!kept.oversize);
    let dropped = walk(weight - 1);
    assert!(dropped.entries.is_empty() && dropped.oversize);
}

/// The files admitted to search are told from what the walk only watches, and
/// a record no stored scan could keep lists none.
#[test]
fn searched_files_are_told_from_watched_entries() {
    let dir = tempfile::tempdir().expect("fixture");
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).expect("fixture");
    std::fs::write(nested.join(".gitignore"), "*.log\n").expect("fixture");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("fixture");
    let walk = |max_weight| {
        let recording = recorder(dir.path(), max_weight);
        assert!(recording.allows(&nested, true));
        assert!(recording.allows(&file, false));
        recording.walked()
    };
    let walked = walk(usize::MAX);
    assert!(walked.entries.contains(&nested));
    assert!(walked.entries.contains(&nested.join(".gitignore")));
    assert!(walked.entries.contains(&file));
    let oversize = walk(path_weight(&file) - 1);
    assert!(oversize.oversize);
}

/// A walked directory's ignore files are entries; a linked one is a
/// dependency no stamp watches.
#[cfg(unix)]
#[test]
fn a_walked_directory_records_its_ignore_inputs() {
    let dir = tempfile::tempdir().expect("fixture");
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).expect("fixture");
    std::fs::write(nested.join(".gitignore"), "*.log\n").expect("fixture");
    let walk = || {
        let recording = recorder(dir.path(), usize::MAX);
        assert!(recording.allows(&nested, true));
        recording.walked()
    };
    let walked = walk();
    assert!(walked.entries.contains(&nested.join(".gitignore")));
    assert!(!walked.untracked);
    std::os::unix::fs::symlink(nested.join(".gitignore"), nested.join(".ignore")).expect("link");
    let linked = walk();
    assert!(linked.untracked);
}

/// A walk that finds something is never stored, so reading each directory's
/// ignore inputs while it walks is wasted: they are read when the record is
/// asked for, which only a whole walk that found nothing does.
#[test]
fn directory_ignore_inputs_are_read_when_the_record_is_taken() {
    let dir = tempfile::tempdir().expect("fixture");
    let nested = (0..6)
        .map(|index| {
            let nested = dir.path().join(format!("n{index}"));
            std::fs::create_dir(&nested).expect("fixture");
            std::fs::write(nested.join(".gitignore"), "*.log\n").expect("fixture");
            nested
        })
        .collect::<Vec<_>>();
    let recording = recorder(dir.path(), usize::MAX);
    let at_start = recording.input_reads.load(Ordering::Relaxed);
    for nested in &nested {
        assert!(recording.allows(nested, true));
    }
    assert_eq!(
        recording.input_reads.load(Ordering::Relaxed),
        at_start,
        "the walk read no directory's ignore inputs"
    );
    let walked = recording.walked();
    assert_eq!(
        recording.input_reads.load(Ordering::Relaxed),
        at_start + nested.len()
    );
    for nested in &nested {
        assert!(walked.entries.contains(&nested.join(".gitignore")));
    }
}

#[test]
fn a_small_walk_reads_its_directory_inputs_on_the_calling_thread() {
    // A thread is worth at least STATS_PER_THREAD lookups.
    let small = STATS_PER_THREAD / STATS_PER_DIRECTORY - 1;
    assert_eq!(input_threads(0), 1);
    assert_eq!(input_threads(2), 1);
    assert_eq!(input_threads(small), 1);
    for dirs in [STATS_PER_THREAD, 10 * STATS_PER_THREAD] {
        let threads = input_threads(dirs);
        assert!(threads >= 1);
        assert!(threads * STATS_PER_THREAD <= dirs * STATS_PER_DIRECTORY);
        assert!(threads <= octocode_engine::cpu::host_cores());
    }
}

/// A searched file the search reported its stamp for is proved by that
/// stamp: the proof takes it instead of stating the file again, and a change
/// to the file after the search fails the proof.
#[test]
fn a_searched_file_is_proved_by_the_stamp_the_search_read() {
    let dir = tempfile::tempdir().expect("fixture");
    let file = dir.path().join("a.txt");
    let other = dir.path().join("b.txt");
    std::fs::write(&file, "x").expect("fixture");
    std::fs::write(&other, "y").expect("fixture");
    let recording = recorder(dir.path(), usize::MAX);
    assert!(recording.allows(&file, false));
    assert!(recording.allows(&other, false));
    let stamp = octocode_engine::stamp::SourceStamp::of(&std::fs::metadata(&file).expect("meta"))
        .expect("stamp");
    recording.searched(&file, stamp);
    let mut walked = recording.walked();
    walked.started = SystemTime::now()
        + octocode_engine::stamp::SourceStamp::SETTLE
        + std::time::Duration::from_secs(1);
    assert_eq!(walked.taken, vec![(file.clone(), stamp)]);
    assert!(
        !walked.entries.contains(&file),
        "a taken file is not stated again"
    );
    assert!(
        walked.entries.contains(&other),
        "an unstamped searched file still is"
    );
    let before = octocode_engine::stamp::stamp_stats_of(&file);
    let proof = walked.proof().expect("a settled walk is proved");
    assert_eq!(
        octocode_engine::stamp::stamp_stats_of(&file),
        before,
        "the proof read no stat of the taken file"
    );
    assert!(proof.holds());
    std::fs::write(&file, "changed after the search").expect("edit");
    assert!(!proof.holds(), "the taken stamp proves the bytes searched");
}
