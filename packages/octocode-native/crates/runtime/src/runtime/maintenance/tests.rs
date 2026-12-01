use super::*;

#[test]
fn provider_only_home_without_tmp_prunes_expired_answers_and_records_the_sweep() {
    use octocode_runtime_base::cache::{CacheClass, CacheConfig, CacheKey, Directory, Disk, Store};
    let home = tempfile::tempdir().unwrap();
    let dir = Directory::ProviderAnswers.path(home.path());
    let store = Store::<u32>::new(CacheConfig::derived(), Some(dir.clone()));
    let key = CacheKey {
        namespace: "maintenance".into(),
        scope: "provider-only".into(),
        resource: "expired".into(),
    };
    let class = CacheClass::Volatile { ttl: INTERVAL };
    assert!(store.put_confirmed(key.clone(), 1, 4, class).1);
    let file = Disk::new(dir).file(&key);
    age_entry(&file, INTERVAL * 2);
    assert!(!home.path().join("tmp").exists());
    assert!(run_if_due(home.path(), INTERVAL));
    assert!(!file.exists(), "the provider answer expired");
    assert!(
        !home.path().join("tmp").exists(),
        "maintenance creates no tmp"
    );
    assert!(!run_if_due(home.path(), INTERVAL), "the sweep was recorded");
}

#[test]
fn a_materialized_snapshot_refreshed_before_maintenance_locks_it_is_kept() {
    let home = tempfile::tempdir().unwrap();
    let root = octocode_tool_github::gh_structure::materialize::materialize_root(home.path());
    let repo = root.join("owner/repo");
    let snapshot = repo.join("commit");
    let manifest = repo.join("commit.manifest.json");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(&manifest, "{}").unwrap();
    age(&snapshot, INTERVAL * 2);
    age(&manifest, INTERVAL * 2);
    BEFORE_SNAPSHOT_LOCK.with(|hook| {
        hook.replace(Some(Box::new(move |snapshot, manifest| {
            let file = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(repo.join("commit.lock"))
                .unwrap();
            let _writer = octocode_io::lock::lock_within(file, Duration::ZERO, Duration::ZERO)
                .expect("writer lock");
            fs::write(snapshot.join("refreshed.txt"), "fresh evidence").unwrap();
            fs::File::open(manifest)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(SystemTime::now()))
                .unwrap();
        })));
    });
    sweep_materialized(&root, INTERVAL, SystemTime::now());
    assert_eq!(
        fs::read_to_string(snapshot.join("refreshed.txt")).unwrap(),
        "fresh evidence"
    );
    assert!(manifest.is_file(), "a writer refreshed this manifest");
    BEFORE_SNAPSHOT_LOCK.with(|hook| assert!(hook.borrow().is_none()));
}

/// Materialized snapshots of the current layout age out by their last
/// write; one whose lock is held (a materialize in progress) stays, and
/// so does a fresh one.
#[test]
fn stale_materialized_snapshots_are_swept_unless_locked() {
    let home = tempfile::tempdir().unwrap();
    let repo = octocode_tool_github::gh_structure::materialize::materialize_root(home.path())
        .join("owner/repo");
    let old = SystemTime::now() - INTERVAL * 2;
    let age = |path: &Path| {
        fs::File::open(path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(old))
            .unwrap();
    };
    for commit in ["stale", "busy", "fresh"] {
        let dir = repo.join(commit);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "x").unwrap();
        let manifest = repo.join(format!("{commit}.manifest.json"));
        fs::write(&manifest, "{}").unwrap();
        if commit != "fresh" {
            age(&dir);
            age(&manifest);
        }
    }
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(repo.join("busy.lock"))
        .unwrap();
    let _lease =
        octocode_io::lock::lock_within(held, Duration::ZERO, Duration::ZERO).expect("held lock");
    assert!(run_if_due(home.path(), INTERVAL));
    assert!(!repo.join("stale").exists());
    assert!(!repo.join("stale.manifest.json").exists());
    assert!(
        repo.join("busy/src/lib.rs").exists(),
        "a held snapshot stays"
    );
    assert!(repo.join("fresh/src/lib.rs").exists());
}

#[test]
fn fresh_home_without_tmp_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    assert!(!run_if_due(home.path(), INTERVAL));
    assert!(!home.path().join("tmp").exists());
}

#[test]
fn automatic_maintenance_preserves_clone_evidence_under_an_old_owner_directory() {
    let home = tempfile::tempdir().unwrap();
    let owner = home.path().join("tmp/clone/owner");
    let checkout = owner.join("repo/main");
    fs::create_dir_all(&checkout).unwrap();
    let evidence = checkout.join("local-notes.txt");
    fs::write(&evidence, "uncommitted evidence").unwrap();
    let old = SystemTime::now() - INTERVAL * 2;
    fs::File::open(&owner)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(old))
        .unwrap();
    assert!(run_if_due(home.path(), INTERVAL));
    assert_eq!(
        fs::read_to_string(evidence).unwrap(),
        "uncommitted evidence"
    );
}

/// A store entry `age` past its save and its last use: its header's save
/// time and its file's modification time both moved back.
fn age_entry(file: &Path, age: Duration) {
    let bytes = fs::read(file).unwrap();
    let split = bytes.iter().position(|byte| *byte == b'\n').unwrap();
    let mut header: serde_json::Value = serde_json::from_slice(&bytes[..split]).unwrap();
    header["storedAtUnix"] = serde_json::json!(
        octocode_runtime_base::civil_date::unix_secs().unsigned_abs() - age.as_secs()
    );
    let mut aged = serde_json::to_vec(&header).unwrap();
    aged.extend_from_slice(&bytes[split..]);
    fs::write(file, aged).unwrap();
    self::age(file, age);
}

/// Every store directory's expired entries go with the daily sweep, by
/// the class each entry was saved under: an expired section plan's text
/// does not wait on disk for the next write to that store (CLS-C30).
/// A live entry stays, and so does an immutable one however old its
/// file: only the store's byte budget evicts it.
#[test]
fn maintenance_prunes_expired_store_entries_and_keeps_live_ones() {
    use octocode_runtime_base::cache::{CacheClass, CacheConfig, CacheKey, Directory, Disk, Store};
    use octocode_tool_clasify::clasify::sections::PLAN_RETENTION;
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("tmp")).unwrap();
    let key = |resource: &str| CacheKey {
        namespace: "maintenance".into(),
        scope: "policy".into(),
        resource: resource.into(),
    };
    let ttl = PLAN_RETENTION.ttl().expect("a plan expires");
    let mut expired = Vec::new();
    let mut kept = Vec::new();
    for directory in Directory::ALL {
        let dir = directory.path(home.path());
        let store = Store::<u32>::new(CacheConfig::derived(), Some(dir.clone()));
        let disk = Disk::new(dir);
        for (name, class) in [
            ("expired", PLAN_RETENTION),
            ("live", PLAN_RETENTION),
            ("immutable", CacheClass::Immutable),
        ] {
            assert!(store.put_confirmed(key(name), 1, 4, class).1);
            let file = disk.file(&key(name));
            if name == "live" {
                kept.push(file);
            } else {
                age_entry(&file, ttl + INTERVAL);
                if name == "expired" {
                    expired.push(file);
                } else {
                    kept.push(file);
                }
            }
        }
    }
    assert!(run_if_due(home.path(), INTERVAL));
    for file in expired {
        assert!(!file.exists(), "{} is past its lifetime", file.display());
    }
    for file in kept {
        assert!(file.exists(), "{} is kept", file.display());
    }
}

#[test]
fn response_cache_controls_retire_answers_with_lost_provider_headers() {
    use octocode_github::{ProviderAnswer, SavedAnswer, SavedAnswers};
    use octocode_providers::saved_answers::KeptAnswers;
    use octocode_runtime_base::cache::Directory;

    let home = tempfile::tempdir().unwrap();
    // Historical layout omitted Vary in registry answers and every OSV header.
    let legacy = home.path().join("cache/provider-answers-v2");
    let current = Directory::ProviderAnswers.path(home.path());
    let saved = SavedAnswer {
        answer: ProviderAnswer {
            request: "OSV record example@stamp".into(),
            status: 200,
            headers: Vec::new(),
            body: "{\"id\":\"example\",\"modified\":\"stamp\"}".into(),
            next: None,
            not_found: None,
        },
        observed_ms: u64::try_from(octocode_runtime_base::civil_date::unix_millis()).unwrap(),
        redirected: false,
    };
    let request = saved.answer.request.clone();
    KeptAnswers::new(Some(legacy.clone())).save("origin", &request, saved.clone());
    assert!(
        KeptAnswers::new(Some(legacy.clone()))
            .load("origin", &request)
            .is_some()
    );
    let store = KeptAnswers::new(Some(current.clone()));
    assert!(
        store.load("origin", &request).is_none(),
        "lost metadata cannot authorize reuse"
    );
    store.save("origin", &request, saved.clone());
    assert!(run_if_due(home.path(), INTERVAL));
    assert!(!legacy.exists(), "the historical provider store is retired");
    assert_eq!(
        KeptAnswers::new(Some(current)).load("origin", &request),
        Some(saved)
    );
}

/// A directory a layout bump retired goes with the daily sweep; a live
/// store directory stays.
#[test]
fn maintenance_removes_retired_directories_and_keeps_live_ones() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("tmp")).unwrap();
    let retired: Vec<_> = octocode_runtime_base::cache::Directory::retired(home.path()).collect();
    let live: Vec<_> = octocode_runtime_base::cache::Directory::ALL
        .into_iter()
        .map(|directory| directory.path(home.path()))
        .collect();
    for dir in retired.iter().chain(&live) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("entry"), "x").unwrap();
    }
    assert!(run_if_due(home.path(), INTERVAL));
    for dir in &retired {
        assert!(!dir.exists(), "{} is retired", dir.display());
    }
    for dir in &live {
        assert!(dir.join("entry").exists(), "{} is live", dir.display());
    }
}

/// The sweep never creates a store directory that no write made.
#[test]
fn maintenance_creates_no_store_directory() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("tmp")).unwrap();
    assert!(run_if_due(home.path(), INTERVAL));
    for directory in octocode_runtime_base::cache::Directory::ALL {
        assert!(!directory.path(home.path()).exists());
    }
}

/// Clone checkouts and the trees an older server wrote keep their own
/// rules: tree directories still age out by their modification time.
#[test]
fn maintenance_still_ages_out_old_tree_directories() {
    let home = tempfile::tempdir().unwrap();
    let old = SystemTime::now() - INTERVAL * 2;
    let stale: Vec<_> = ["tmp/tree/old", "tmp/tree-staging/old"]
        .into_iter()
        .map(|dir| home.path().join(dir))
        .collect();
    for dir in &stale {
        fs::create_dir_all(dir).unwrap();
        fs::File::open(dir)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(old))
            .unwrap();
    }
    assert!(run_if_due(home.path(), INTERVAL));
    for dir in stale {
        assert!(!dir.exists(), "{} still ages out", dir.display());
    }
}

fn age(path: &Path, by: Duration) {
    fs::File::open(path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(SystemTime::now() - by))
        .unwrap();
}

/// A due startup sweep removes URL captures past their published
/// retention; a capture still inside its retention is kept.
#[test]
fn url_captures_past_their_retention_are_removed() {
    let home = tempfile::tempdir().unwrap();
    let retention = Duration::from_secs(60 * 60);
    let root = octocode_tool_clasify::source_capture::url::capture_root(home.path());
    let expired = root.join("expired");
    let live = root.join("live");
    for capture in [&expired, &live] {
        fs::create_dir_all(capture).unwrap();
        fs::write(capture.join("source.txt"), "captured text").unwrap();
    }
    age(&expired, retention * 2);
    age(&live, retention / 2);
    assert!(run_if_due(home.path(), retention));
    assert!(!expired.exists(), "an expired capture is removed");
    assert_eq!(
        fs::read_to_string(live.join("source.txt")).unwrap(),
        "captured text"
    );
}

#[test]
fn an_unwritable_marker_is_not_a_recorded_sweep() {
    let home = tempfile::tempdir().unwrap();
    // A directory where the marker file belongs makes its write fail.
    fs::create_dir_all(home.path().join("tmp")).unwrap();
    fs::create_dir(home.path().join(MARKER)).unwrap();
    assert!(!run_if_due(home.path(), INTERVAL));
}

#[test]
fn existing_tmp_is_swept_once_and_writes_only_the_marker() {
    let home = tempfile::tempdir().unwrap();
    let tmp = home.path().join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    assert!(run_if_due(home.path(), INTERVAL));
    assert!(home.path().join(MARKER).is_file());
    assert!(!tmp.join("session-stats.json").exists());
    assert!(!run_if_due(home.path(), INTERVAL));
}

/// A server that stays up sweeps again once the 24 h gate reopens, with no
/// restart; closing it stops the task.
#[tokio::test]
async fn a_live_runtime_sweeps_a_stale_snapshot_when_the_gate_reopens() {
    let home = tempfile::tempdir().unwrap();
    let repo = octocode_tool_github::gh_structure::materialize::materialize_root(home.path())
        .join("owner/repo");
    let snapshot = repo.join("abc");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("lib.rs"), "x").unwrap();
    // The start-of-process sweep records its marker and keeps the fresh snapshot.
    let start = SystemTime::now();
    assert!(run_if_due_at(home.path(), INTERVAL, start));
    assert!(snapshot.is_dir());

    let later = start + INTERVAL + Duration::from_secs(60);
    let periodic = Periodic::default();
    periodic.start(
        home.path().to_path_buf(),
        INTERVAL,
        Duration::from_millis(5),
        Arc::new(move || later),
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        while snapshot.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the periodic sweep removed the stale snapshot");

    periodic.close().await;
    assert!(
        periodic.task.lock().unwrap().is_none(),
        "close ends the sweep task"
    );
}

fn unused_dead_pid() -> u32 {
    (4_000_000_001..4_000_001_000)
        .find(|&pid| {
            pid != std::process::id() && !octocode_runtime_base::process_status::is_alive(pid)
        })
        .expect("unused pid")
}

#[test]
fn maintenance_sweeps_scip_dead_pid_stages_ratelimit_empty_materialize_and_local_index_packs() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let now = SystemTime::now();
    let dead_pid = unused_dead_pid();
    let live_pid = std::process::id();

    // 1. `<graph>/scip/`: dead-PID `.tmp` and expired `.scip` removed; live-PID `.tmp` and fresh `.scip` kept.
    let scip_dir =
        octocode_lsp::scip_run::scip_cache_root(&home.join(".octocode/graph")).join("tag");
    fs::create_dir_all(&scip_dir).unwrap();
    let dead_scip_tmp = scip_dir.join(format!("deadkey.{dead_pid}.tmp"));
    let live_scip_tmp = scip_dir.join(format!("livekey.{live_pid}.tmp"));
    let expired_scip = scip_dir.join("expiredkey.scip");
    let expired_scip_lock = scip_dir.join("expiredkey.lock");
    let fresh_scip = scip_dir.join("freshkey.scip");
    for file in [
        &dead_scip_tmp,
        &live_scip_tmp,
        &expired_scip,
        &expired_scip_lock,
        &fresh_scip,
    ] {
        fs::write(file, b"scip").unwrap();
    }
    let expired_scip_time = now
        - octocode_runtime_base::cache::LocalIndexStore::default_max_age()
        - Duration::from_secs(60);
    for file in [&expired_scip, &expired_scip_lock] {
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(expired_scip_time)
            .unwrap();
    }

    // 2. `tmp/clone-tmp` and `tmp/materialize-git`: dead-PID dirs removed, live-PID dirs preserved.
    let clone_tmp = octocode_tool_github::gh_git::stage_root(&home);
    let dead_clone = clone_tmp.join(format!("deadbeef-repo-{dead_pid}-1"));
    let live_clone = clone_tmp.join(format!("deadbeef-repo-{live_pid}-2"));
    fs::create_dir_all(&dead_clone).unwrap();
    fs::create_dir_all(&live_clone).unwrap();
    fs::write(dead_clone.join("pack"), b"x").unwrap();
    fs::write(live_clone.join("pack"), b"x").unwrap();

    let mat_git = home.join("tmp/materialize-git");
    let dead_mat = mat_git.join(format!("{dead_pid}-1"));
    let live_mat = mat_git.join(format!("{live_pid}-2"));
    fs::create_dir_all(&dead_mat).unwrap();
    fs::create_dir_all(&live_mat).unwrap();
    fs::write(dead_mat.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
    fs::write(live_mat.join("HEAD"), b"ref: refs/heads/main\n").unwrap();

    // 3. `tmp/ratelimit` expired vs fresh + empty `tmp/materialize` parent dirs.
    let ratelimit = home.join("tmp/ratelimit");
    fs::create_dir_all(&ratelimit).unwrap();
    let expired_rl = ratelimit.join("expired.json");
    let fresh_rl = ratelimit.join("fresh.json");
    fs::write(&expired_rl, b"{}").unwrap();
    fs::write(&fresh_rl, b"{}").unwrap();
    fs::File::options()
        .write(true)
        .open(&expired_rl)
        .unwrap()
        .set_modified(now - INTERVAL - Duration::from_secs(60))
        .unwrap();

    let empty_materialize = home.join("tmp/materialize/trees/empty-owner/empty-repo");
    fs::create_dir_all(&empty_materialize).unwrap();

    // 4. `local-index-v2` `.pack` for a deleted workspace + `Directory::RETIRED`.
    let retired = home.join("cache/local-index-v1");
    fs::create_dir_all(&retired).unwrap();
    fs::write(retired.join("old.bin"), b"legacy").unwrap();

    let deleted_ws = temp.path().join("deleted_ws");
    fs::create_dir_all(deleted_ws.join(".git")).unwrap();
    let deleted_file = deleted_ws.join("lib.rs");
    fs::write(&deleted_file, "pub fn gone() {}\n").unwrap();
    use octocode_engine::search::trigram_index::{
        IndexPersistence, PersistedFileIndex, PersistedFilter,
    };
    let index_root = home.join("cache/local-index-v2");
    let index_store = octocode_runtime_base::cache::LocalIndexStore::new(index_root.clone());
    index_store.record_file(
        &deleted_file,
        PersistedFileIndex {
            file_name: "lib.rs".to_owned(),
            stamp: octocode_engine::stamp::SourceStamp {
                size: 16,
                modified_ns: 1,
                changed_ns: 1,
                inode: 1,
            },
            ascii_only: true,
            judged_masked: Some(0),
            line_count: Some(1),
            sha256: Some([1; 32]),
            filter: PersistedFilter::Sorted(vec![1, 2].into_boxed_slice()),
        },
    );
    index_store.flush();
    fs::remove_dir_all(&deleted_ws).unwrap();

    assert!(run_if_due_at(&home, INTERVAL, now));

    assert!(!dead_scip_tmp.exists(), "dead-PID SCIP .tmp must be swept");
    assert!(live_scip_tmp.exists(), "live-PID SCIP .tmp must be kept");
    assert!(!expired_scip.exists(), "expired .scip must be swept");
    assert!(
        !expired_scip_lock.exists(),
        "expired .scip lock must be swept"
    );
    assert!(fresh_scip.exists(), "fresh .scip must be kept");

    assert!(
        !dead_clone.exists(),
        "dead-PID clone-tmp stage must be swept"
    );
    assert!(live_clone.exists(), "live-PID clone-tmp stage must be kept");
    assert!(
        !dead_mat.exists(),
        "dead-PID materialize-git stage must be swept"
    );
    assert!(
        live_mat.exists(),
        "live-PID materialize-git stage must be kept"
    );

    assert!(
        !expired_rl.exists(),
        "expired ratelimit entry must be swept"
    );
    assert!(fresh_rl.exists(), "fresh ratelimit entry must be kept");
    assert!(
        !home.join("tmp/materialize").exists(),
        "empty materialize directory tree must be pruned"
    );
    assert!(!retired.exists(), "retired cache directory must be swept");
    let remaining_ws_dirs: Vec<_> = fs::read_dir(&index_root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|ft| ft.is_dir()))
        .collect();
    assert!(
        remaining_ws_dirs.is_empty(),
        "deleted workspace pack dir must be pruned: {remaining_ws_dirs:?}"
    );
}
