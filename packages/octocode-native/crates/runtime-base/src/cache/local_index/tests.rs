use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant, SystemTime};

use crate::cache::{bump_cache_epoch, read_cache_epoch};
use octocode_engine::search::trigram_index::{
    IndexPersistence, PersistedFileIndex, PersistedFilter, evict_path, known_line_count,
    record_bytes_with,
};
use octocode_engine::stamp::SourceStamp;

use super::{LocalIndexStore, ROOT_MARKER, WORKSPACE_PACK_BUCKETS, is_write_circuit_error};

/// A fake GitHub token: `ghp_` and 36 alphanumerics.
const TOKEN: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";

fn stamp(seed: u64) -> SourceStamp {
    SourceStamp {
        size: 128 + seed,
        modified_ns: 1_000_000 + seed,
        changed_ns: 1_000_000 + seed,
        inode: 500 + seed,
    }
}

fn entry(name: &str, seed: u64, lines: u32) -> PersistedFileIndex {
    PersistedFileIndex {
        file_name: name.to_owned(),
        stamp: stamp(seed),
        ascii_only: true,
        judged_masked: Some(0),
        line_count: Some(lines),
        sha256: Some([u8::try_from(seed % 251).unwrap_or(1); 32]),
        filter: PersistedFilter::Sorted(vec![10, 20, 30].into_boxed_slice()),
    }
}

#[test]
fn sixteen_threads_load_cold_subtree_pack_once_without_stampede() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");
    let sub_a = ws.path().join("packages").join("alpha").join("src");
    let sub_b = ws.path().join("packages").join("beta").join("src");
    std::fs::create_dir_all(&sub_a).expect("sub_a");
    std::fs::create_dir_all(&sub_b).expect("sub_b");

    let file_a = sub_a.join("a.rs");
    let file_b = sub_b.join("b.rs");

    let writer = LocalIndexStore::new(home.path().join("cache/local-index"));
    writer.record_file(&file_a, entry("a.rs", 1, 101));
    writer.record_file(&file_b, entry("b.rs", 2, 202));
    writer.flush();

    evict_path(&file_a);
    evict_path(&file_b);

    let reader = Arc::new(LocalIndexStore::new(home.path().join("cache/local-index")));
    let barrier = Arc::new(Barrier::new(16));
    let mut handles = Vec::with_capacity(16);
    for idx in 0..16usize {
        let reader = Arc::clone(&reader);
        let barrier = Arc::clone(&barrier);
        let dir = if idx % 2 == 0 {
            sub_a.clone()
        } else {
            sub_b.clone()
        };
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            reader.ensure_directory_loaded(&dir);
        }));
    }
    for handle in handles {
        handle.join().expect("worker joined");
    }

    assert_eq!(
        reader.pack_disk_reads(),
        1,
        "all 16 threads requesting the same cold top-level subtree pack must perform exactly 1 disk read"
    );
    assert_eq!(
        known_line_count(&file_a, stamp(1), Some(reader.as_ref())),
        Some(101)
    );
    assert_eq!(
        known_line_count(&file_b, stamp(2), Some(reader.as_ref())),
        Some(202)
    );
}

#[test]
fn concurrent_subtree_and_same_bucket_flushes_commute_without_data_loss() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");

    let index_root = home.path().join("cache/local-index");
    let store_one = Arc::new(LocalIndexStore::new(index_root.clone()));
    let store_two = Arc::new(LocalIndexStore::new(index_root.clone()));

    // Disjoint top-level subtrees (`crates` vs `skills`) AND shared top-level
    // subtree (`shared/mod_a` vs `shared/mod_b` mapping to the same `.pack`).
    let dir_crates = ws.path().join("crates").join("engine");
    let dir_skills = ws.path().join("skills").join("research");
    let dir_shared_a = ws.path().join("shared").join("mod_a");
    let dir_shared_b = ws.path().join("shared").join("mod_b");
    for d in [&dir_crates, &dir_skills, &dir_shared_a, &dir_shared_b] {
        std::fs::create_dir_all(d).expect("mkdir");
    }

    store_one.record_file(&dir_crates.join("lib.rs"), entry("lib.rs", 11, 110));
    store_one.record_file(&dir_shared_a.join("one.rs"), entry("one.rs", 12, 120));

    store_two.record_file(&dir_skills.join("skill.rs"), entry("skill.rs", 21, 210));
    store_two.record_file(&dir_shared_b.join("two.rs"), entry("two.rs", 22, 220));

    let barrier = Arc::new(Barrier::new(2));
    let b1 = Arc::clone(&barrier);
    let s1 = Arc::clone(&store_one);
    let t1 = std::thread::spawn(move || {
        b1.wait();
        s1.flush();
    });
    let b2 = Arc::clone(&barrier);
    let s2 = Arc::clone(&store_two);
    let t2 = std::thread::spawn(move || {
        b2.wait();
        s2.flush();
    });
    t1.join().expect("flush 1");
    t2.join().expect("flush 2");

    // Verify <= 64 packfiles exist under the workspace directory.
    let ws_dirs: Vec<_> = std::fs::read_dir(&index_root)
        .expect("read index root")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(ws_dirs.len(), 1);
    let pack_count = std::fs::read_dir(ws_dirs[0].path())
        .expect("read ws dir")
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("pack"))
        .count();
    assert!(
        pack_count >= 1 && pack_count <= usize::from(WORKSPACE_PACK_BUCKETS),
        "unexpected pack count: {pack_count}"
    );

    for path in [
        dir_crates.join("lib.rs"),
        dir_skills.join("skill.rs"),
        dir_shared_a.join("one.rs"),
        dir_shared_b.join("two.rs"),
    ] {
        evict_path(&path);
    }
    let verifier = LocalIndexStore::new(index_root);
    assert_eq!(
        known_line_count(&dir_crates.join("lib.rs"), stamp(11), Some(&verifier)),
        Some(110)
    );
    assert_eq!(
        known_line_count(&dir_skills.join("skill.rs"), stamp(21), Some(&verifier)),
        Some(210)
    );
    assert_eq!(
        known_line_count(&dir_shared_a.join("one.rs"), stamp(12), Some(&verifier)),
        Some(120)
    );
    assert_eq!(
        known_line_count(&dir_shared_b.join("two.rs"), stamp(22), Some(&verifier)),
        Some(220)
    );
}

#[test]
fn flat_directory_exceeding_4096_files_is_indexed_completely() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");
    let flat_dir = ws.path().join("flat");
    std::fs::create_dir_all(&flat_dir).expect("flat dir");

    let index_root = home.path().join("cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());
    for i in 0..4_500u64 {
        let name = format!("f_{i:04}.rs");
        store.record_file(&flat_dir.join(&name), entry(&name, i + 1, (i + 10) as u32));
    }
    store.flush();

    evict_path(&flat_dir.join("f_0000.rs"));
    evict_path(&flat_dir.join("f_4499.rs"));
    let fresh = LocalIndexStore::new(index_root);
    assert_eq!(
        known_line_count(&flat_dir.join("f_0000.rs"), stamp(1), Some(&fresh)),
        Some(10)
    );
    assert_eq!(
        known_line_count(&flat_dir.join("f_4499.rs"), stamp(4_500), Some(&fresh)),
        Some(4_509)
    );
}

#[test]
fn corrupt_pack_is_unlinked_without_failing_caller_and_recovers() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");
    let src_dir = ws.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("src");

    let index_root = home.path().join("cache/local-index");
    let writer = LocalIndexStore::new(index_root.clone());
    let coord = writer.coord_for_dir(&src_dir);
    let pack_path = writer.pack_path(&coord);

    writer.record_file(&src_dir.join("main.rs"), entry("main.rs", 7, 77));
    writer.flush();
    assert!(pack_path.exists());

    // Corrupt payload bytes on disk.
    let mut raw = std::fs::read(&pack_path).expect("read pack");
    let last = raw.len() - 1;
    raw[last] ^= 0xFF;
    std::fs::write(&pack_path, &raw).expect("overwrite corrupt pack");

    evict_path(&src_dir.join("main.rs"));
    let reader = LocalIndexStore::new(index_root);
    assert_eq!(
        known_line_count(&src_dir.join("main.rs"), stamp(7), Some(&reader)),
        None,
        "corrupt pack must miss cleanly without panicking"
    );
    assert!(
        !pack_path.exists(),
        "corrupt pack must be quarantined/unlinked on detection"
    );

    // Subsequent flush writes a healthy replacement pack.
    reader.record_file(&src_dir.join("main.rs"), entry("main.rs", 7, 77));
    reader.flush();
    assert!(pack_path.exists());
    evict_path(&src_dir.join("main.rs"));
    reader.reset();
    assert_eq!(
        known_line_count(&src_dir.join("main.rs"), stamp(7), Some(&reader)),
        Some(77)
    );
}

#[test]
fn reset_evicts_trigrams_and_pack_memo_for_coherent_rehydration() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");
    let src = ws.path().join("app");
    std::fs::create_dir_all(&src).expect("app");
    let file = src.join("mod.rs");

    let store = LocalIndexStore::new(home.path().join("cache/local-index"));
    store.record_file(&file, entry("mod.rs", 99, 321));
    store.flush();

    evict_path(&file);
    store.reset();
    assert_eq!(store.pack_disk_reads(), 0);
    assert_eq!(known_line_count(&file, stamp(99), None), None);

    // First query after eviction re-hydrates from disk.
    assert_eq!(known_line_count(&file, stamp(99), Some(&store)), Some(321));
    assert_eq!(store.pack_disk_reads(), 1);

    // Second query hits hydrated memo without re-reading disk.
    assert_eq!(known_line_count(&file, stamp(99), Some(&store)), Some(321));
    assert_eq!(store.pack_disk_reads(), 1);

    // Evicting both TRIGRAMS and hydrated_packs re-hydrates cleanly on next query.
    evict_path(&file);
    store.reset();
    assert_eq!(known_line_count(&file, stamp(99), None), None);
    assert_eq!(known_line_count(&file, stamp(99), Some(&store)), Some(321));
    assert_eq!(store.pack_disk_reads(), 2);
}

#[test]
fn write_circuit_breaker_skips_flushes_for_60s_and_recovers_after_window() {
    assert!(is_write_circuit_error(&std::io::Error::from(
        std::io::ErrorKind::ReadOnlyFilesystem
    )));
    assert!(is_write_circuit_error(&std::io::Error::from(
        std::io::ErrorKind::PermissionDenied
    )));
    assert!(is_write_circuit_error(&std::io::Error::from(
        std::io::ErrorKind::StorageFull
    )));

    let home = tempfile::tempdir().expect("home");
    let store = LocalIndexStore::new(home.path().join("cache/local-index"));
    let t0 = Instant::now();

    store.note_write_error(
        &std::io::Error::from(std::io::ErrorKind::ReadOnlyFilesystem),
        t0,
    );
    assert!(store.is_circuit_open_at(t0 + Duration::from_secs(10)));
    assert!(store.is_circuit_open_at(t0 + Duration::from_secs(59)));

    // Flushes while circuit is open make zero disk write attempts.
    let virtual_file = Path::new("/virtual/ws/src/lib.rs");
    store.record_file(virtual_file, entry("lib.rs", 5, 50));
    store.flush_at(t0 + Duration::from_secs(30));
    assert_eq!(store.pack_disk_writes(), 0);

    // After 60s window expires, circuit closes and flushes resume.
    let after = t0 + Duration::from_secs(61);
    assert!(!store.is_circuit_open_at(after));
    store.record_file(virtual_file, entry("lib.rs", 5, 50));
    store.flush_at(after);
    assert_eq!(store.pack_disk_writes(), 1);
}

#[test]
fn prune_home_sweeps_missing_workspaces_deleted_files_and_expired_packs() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("home");

    let ws_live = temp.path().join("ws_live");
    let ws_deleted = temp.path().join("ws_deleted");
    let ws_expired = temp.path().join("ws_expired");
    for ws in [&ws_live, &ws_deleted, &ws_expired] {
        std::fs::create_dir_all(ws.join(".git")).expect("git");
        std::fs::create_dir_all(ws.join("src")).expect("src");
    }

    let keep_file = ws_live.join("src/keep.rs");
    let gone_file = ws_live.join("src/gone.rs");
    let deleted_ws_file = ws_deleted.join("src/lib.rs");
    let expired_ws_file = ws_expired.join("src/old.rs");
    for file in [&keep_file, &gone_file, &deleted_ws_file, &expired_ws_file] {
        std::fs::write(file, "pub fn demo_symbol() {}\n").expect("write");
    }

    let index_root = home.join("cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());
    store.record_file(&keep_file, entry("keep.rs", 10, 11));
    store.record_file(&gone_file, entry("gone.rs", 11, 12));
    store.record_file(&deleted_ws_file, entry("lib.rs", 20, 21));
    store.record_file(&expired_ws_file, entry("old.rs", 30, 31));
    store.flush();

    let live_coord = store.coord_for_dir(&ws_live.join("src"));
    let deleted_coord = store.coord_for_dir(&ws_deleted.join("src"));
    let expired_coord = store.coord_for_dir(&ws_expired.join("src"));
    assert!(
        index_root
            .join(&*live_coord.workspace_id)
            .join(ROOT_MARKER)
            .is_file()
    );

    // Delete `ws_deleted` wholesale and `gone.rs` inside `ws_live`.
    std::fs::remove_dir_all(&ws_deleted).expect("remove deleted ws");
    std::fs::remove_file(&gone_file).expect("remove deleted file");

    let now = SystemTime::now();
    let expired_pack = store.pack_path(&expired_coord);
    std::fs::File::options()
        .write(true)
        .open(&expired_pack)
        .expect("open expired pack")
        .set_modified(now - LocalIndexStore::default_max_age() - Duration::from_secs(120))
        .expect("backdate expired pack");

    // Stale `.tmp` (> 10m) and unlocked orphan `.lock` should be swept; fresh `.tmp` stays.
    let live_ws_dir = index_root.join(&*live_coord.workspace_id);
    let stale_tmp = live_ws_dir.join("00.pack.999999.tmp");
    let fresh_tmp = live_ws_dir.join("01.pack.999999.tmp");
    let orphan_lock = live_ws_dir.join("fe.pack.lock");
    std::fs::write(&stale_tmp, b"partial").expect("stale tmp");
    std::fs::File::options()
        .write(true)
        .open(&stale_tmp)
        .expect("open stale tmp")
        .set_modified(now - crate::cache::CONTINUATION_IDLE - Duration::from_secs(60))
        .expect("backdate stale tmp");
    std::fs::write(&fresh_tmp, b"in-flight").expect("fresh tmp");
    std::fs::write(&orphan_lock, b"").expect("orphan lock");

    LocalIndexStore::prune_home(&home, u64::MAX, LocalIndexStore::default_max_age(), now);

    assert!(
        !index_root.join(&*deleted_coord.workspace_id).exists(),
        "deleted workspace dir must be dropped via .root"
    );
    assert!(
        !index_root.join(&*expired_coord.workspace_id).exists(),
        "expired pack and emptied workspace dir must be removed"
    );
    assert!(!stale_tmp.exists(), "stale .tmp must be removed");
    assert!(fresh_tmp.exists(), "fresh .tmp must be preserved");
    assert!(
        !orphan_lock.exists(),
        "orphan unlocked .lock must be removed"
    );
    assert!(store.pack_path(&live_coord).is_file());

    // Re-hydrating from compacted `ws_live` pack restores `keep.rs` and drops `gone.rs`.
    evict_path(&keep_file);
    evict_path(&gone_file);
    let reloaded = LocalIndexStore::new(index_root);
    assert_eq!(
        known_line_count(&keep_file, stamp(10), Some(&reloaded)),
        Some(11)
    );
    assert_eq!(
        known_line_count(&gone_file, stamp(11), Some(&reloaded)),
        None
    );
}

#[test]
fn prune_trims_oldest_packs_to_byte_budget_and_bumps_cache_epoch_monotonically() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("home");
    assert_eq!(read_cache_epoch(&home), 0);
    let e1 = bump_cache_epoch(&home).expect("epoch 1");
    let e2 = bump_cache_epoch(&home).expect("epoch 2");
    assert!(e1 > 0);
    assert!(
        e2 > e1,
        "bump_cache_epoch must strictly advance ({e1} -> {e2})"
    );
    assert_eq!(read_cache_epoch(&home), e2);

    let index_root = home.join("cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());
    assert_eq!(store.initial_cache_epoch(), e2);

    let base = SystemTime::now();
    let mut coords = Vec::new();
    for (idx, name) in ["ws_oldest", "ws_middle", "ws_newest"]
        .into_iter()
        .enumerate()
    {
        let ws = temp.path().join(name);
        std::fs::create_dir_all(ws.join(".git")).expect("git");
        std::fs::create_dir_all(ws.join("src")).expect("src");
        let file = ws.join("src/lib.rs");
        std::fs::write(&file, "pub fn budget_target() {}\n").expect("write");
        let seed = u64::try_from(idx + 1).expect("seed");
        let lines = u32::try_from(100 + seed).expect("lines");
        store.record_file(&file, entry("lib.rs", seed, lines));
        store.flush();
        let coord = store.coord_for_dir(&ws.join("src"));
        let pack = store.pack_path(&coord);
        std::fs::File::options()
            .write(true)
            .open(&pack)
            .expect("open pack")
            .set_modified(base - Duration::from_secs(u64::try_from((3 - idx) * 30).expect("secs")))
            .expect("set mtime");
        coords.push(coord);
    }

    let newest_pack = store.pack_path(&coords[2]);
    let single_pack_bytes = std::fs::metadata(&newest_pack).expect("meta").len();
    let max_bytes = single_pack_bytes + single_pack_bytes / 2;

    store.prune(max_bytes, LocalIndexStore::default_max_age(), base);

    assert!(
        !index_root.join(&*coords[0].workspace_id).exists(),
        "oldest pack and emptied workspace dir must be trimmed"
    );
    assert!(
        !index_root.join(&*coords[1].workspace_id).exists(),
        "second-oldest pack and emptied workspace dir must be trimmed"
    );
    assert!(
        newest_pack.is_file(),
        "newest pack must survive within budget"
    );
}

#[test]
fn read_existing_pack_into_propagates_io_errors_and_prune_respects_pack_locks_and_staging() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("home");
    let index_root = home.join("cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());

    let ws = temp.path().join("ws_lock");
    std::fs::create_dir_all(ws.join(".git")).expect("git");
    std::fs::create_dir_all(ws.join("src")).expect("src");
    let file = ws.join("src/a.rs");
    std::fs::write(&file, "pub fn a() {}\n").expect("write");
    store.record_file(&file, entry("a.rs", 1, 10));
    store.flush();
    let coord = store.coord_for_dir(&ws.join("src"));
    let pack = store.pack_path(&coord);
    let lock_path = store.lock_path(&coord);
    assert!(pack.is_file());

    // 1. Prune must recognize `.{bucket}.pack-{hex}.tmp` staging files and keep
    //    their companion `.pack.lock`.
    let ws_dir = pack.parent().expect("ws dir");
    let staging = ws_dir.join(format!(
        ".{}-deadbeef.tmp",
        pack.file_name()
            .and_then(|s| s.to_str())
            .expect("pack name")
    ));
    let orphan_lock = ws_dir.join("ff.pack.lock");
    let staged_lock = ws_dir.join("fe.pack.lock");
    let staged_fe = ws_dir.join(".fe.pack-01234567.tmp");
    std::fs::write(&staging, b"tmp").expect("staging");
    std::fs::write(&orphan_lock, b"").expect("orphan lock");
    std::fs::write(&staged_lock, b"").expect("staged lock");
    std::fs::write(&staged_fe, b"tmp").expect("staged fe");

    // 2. Age the pack past max_age, hold its `.pack.lock`, and verify prune
    //    does NOT unlink the locked pack.
    let now = SystemTime::now();
    std::fs::File::options()
        .write(true)
        .open(&pack)
        .expect("open pack")
        .set_modified(now - Duration::from_secs(7200))
        .expect("age pack");
    let held_lock = super::try_lock_existing_or_create(&lock_path).expect("hold pack lock");
    store.prune(0, Duration::from_secs(60), now);
    assert!(pack.is_file(), "locked expired pack must not be unlinked");
    assert!(
        staged_lock.exists(),
        "lock companion of fresh `.fe.pack-<hex>.tmp` staging file must be kept"
    );
    assert!(
        !orphan_lock.exists(),
        "unlocked orphan lock with no pack or staging file should be removed"
    );
    drop(held_lock);

    // 3. `read_existing_pack_into` returns Err on non-NotFound I/O error
    //    (parent path is a regular file -> ENOTDIR) instead of silently ignoring.
    let not_a_dir = temp.path().join("not-a-dir");
    std::fs::write(&not_a_dir, b"x").expect("regular file");
    let bad_pack = not_a_dir.join("00.pack");
    assert!(
        super::read_existing_pack_bytes(&bad_pack).is_err(),
        "non-NotFound I/O error must propagate so flush aborts"
    );

    // 4. `load_pack_single_flight` must not mark a pack hydrated on transient I/O error.
    let err_root = temp.path().join("err-index");
    std::fs::create_dir_all(&err_root).expect("err root");
    let ws_blocker = err_root.join(&*coord.workspace_id);
    std::fs::write(&ws_blocker, b"not a directory").expect("file blocking ws dir");
    let err_store = LocalIndexStore::new(err_root);
    err_store.load_pack_single_flight(&coord);
    assert!(
        err_store.hydrated_packs.get(&coord).is_none(),
        "transient I/O error must not permanently mark pack hydrated"
    );
}

/// Every file under `root` whose bytes hold `needle`.
fn files_holding(root: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for item in std::fs::read_dir(&dir).expect("read dir").flatten() {
            let path = item.path();
            if path.is_dir() {
                stack.push(path);
            } else if std::fs::read(&path)
                .expect("read file")
                .windows(needle.len())
                .any(|window| window == needle)
            {
                found.push(path);
            }
        }
    }
    found
}

/// A path a reply shows redacted (a file, a directory or a workspace root
/// named after a credential) is indexed and resolves by its true path in
/// this process, yet no file the index persists under the home holds it. A
/// clean file beside it still persists and resolves from disk in a later
/// process, where the held one is indexed again on its next read.
#[test]
fn a_path_a_reply_redacts_is_held_in_memory_and_no_persisted_file_names_it() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("home");
    let loose = temp.path().join("loose");
    let ws = temp.path().join("ws");
    let named_root = temp.path().join(format!("repo-{TOKEN}"));
    for (dir, marker) in [(&loose, false), (&ws, true), (&named_root, true)] {
        std::fs::create_dir_all(dir).expect("dir");
        if marker {
            std::fs::create_dir_all(dir.join(".git")).expect(".git");
        }
    }
    let held = [
        loose.join(format!("deploy-{TOKEN}.txt")),
        ws.join(TOKEN).join("notes.txt"),
        named_root.join("src").join("lib.txt"),
    ];
    let clean = ws.join("src").join("clean.txt");
    let security = crate::security::ContentSecurity::new();
    for path in &held {
        let shown = path.to_str().expect("utf-8 path");
        assert!(
            security.sanitize_leaf(shown).is_some(),
            "a reply shows {shown} redacted"
        );
    }
    assert!(
        security
            .sanitize_leaf(clean.to_str().expect("utf-8 path"))
            .is_none()
    );

    let text = "needle\n".repeat(3);
    let index_root = home.join("cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());
    let mut stamps = Vec::new();
    for path in held.iter().chain([&clean]) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
        std::fs::write(path, &text).expect("write");
        let meta = std::fs::symlink_metadata(path).expect("meta");
        let stamp = SourceStamp::of(&meta).expect("stamp");
        record_bytes_with(path, stamp, text.as_bytes(), None, Some(&store));
        stamps.push((path.clone(), stamp));
    }
    store.flush();

    for (path, stamp) in &stamps {
        assert_eq!(
            known_line_count(path, *stamp, Some(&store)),
            Some(3),
            "this process resolves {} by its true path",
            path.display()
        );
    }
    assert!(
        !files_holding(&home, b"clean.txt").is_empty(),
        "the clean file persists"
    );
    assert_eq!(
        files_holding(&home, TOKEN.as_bytes()),
        Vec::<PathBuf>::new(),
        "no persisted file holds the name a reply redacts"
    );

    for (path, _) in &stamps {
        evict_path(path);
    }
    let fresh = LocalIndexStore::new(index_root);
    for (path, stamp) in &stamps {
        let expected = (path == &clean).then_some(3);
        assert_eq!(
            known_line_count(path, *stamp, Some(&fresh)),
            expected,
            "{}",
            path.display()
        );
    }
}

/// A pack written before the store held such paths and texts in memory
/// (formats `v2`, `v3`) may name one or hold a filter of text a read
/// redacts: a flush into its bucket discards it rather than merging its
/// entries forward, and the files flushed with it persist.
#[test]
fn a_pack_from_before_the_rule_is_discarded_not_merged() {
    for version in [0x02, 0x03] {
        let temp = tempfile::tempdir().expect("temp");
        let dir = temp.path().join("loose");
        std::fs::create_dir_all(&dir).expect("dir");
        let named = format!("deploy-{TOKEN}.txt");
        std::fs::write(dir.join(&named), "needle\n").expect("write named");
        let index_root = temp.path().join("home/cache/local-index");
        let store = LocalIndexStore::new(index_root.clone());
        let pack = store.pack_path(&store.coord_for_dir(&dir));
        let mut legacy = octocode_engine::search::trigram_index::encode_subtree_pack(&[
            octocode_engine::search::trigram_index::SubtreeDirEntries {
                dir: dir.clone(),
                entries: vec![entry(&named, 1, 1)],
            },
        ])
        .expect("encode");
        // The older magic over the same records; the checksum covers the payload.
        legacy[4] = version;
        std::fs::create_dir_all(pack.parent().expect("workspace dir")).expect("workspace dir");
        std::fs::write(&pack, &legacy).expect("legacy pack");

        let clean = dir.join("clean.txt");
        store.record_file(&clean, entry("clean.txt", 2, 2));
        store.flush();

        assert_eq!(
            files_holding(temp.path().join("home").as_path(), TOKEN.as_bytes()),
            Vec::<PathBuf>::new(),
            "v{version}"
        );
        evict_path(&clean);
        let fresh = LocalIndexStore::new(index_root);
        assert_eq!(known_line_count(&clean, stamp(2), Some(&fresh)), Some(2));
    }
}

/// A file whose read redacts a secret in it is indexed in this process's
/// memo alone: a filter on disk is of text a read shows as it is, since the
/// exact trigrams of a small file spell most of it. A clean file beside it
/// persists.
#[test]
fn a_file_whose_read_redacts_a_secret_is_indexed_in_memory_only() {
    let temp = tempfile::tempdir().expect("temp");
    let ws = temp.path().join("ws");
    std::fs::create_dir_all(ws.join(".git")).expect(".git");
    let secret = ws.join("settings.txt");
    let clean = ws.join("clean.txt");
    let index_root = temp.path().join("home/cache/local-index");
    let store = LocalIndexStore::new(index_root.clone());
    let mut stamps = Vec::new();
    for (path, text) in [
        (&secret, format!("token = \"{TOKEN}\"\n")),
        (&clean, "needle\n".to_owned()),
    ] {
        std::fs::write(path, &text).expect("write");
        let meta = std::fs::symlink_metadata(path).expect("meta");
        let stamp = SourceStamp::of(&meta).expect("stamp");
        record_bytes_with(path, stamp, text.as_bytes(), None, Some(&store));
        stamps.push((path.clone(), stamp));
    }
    store.flush();
    for (path, stamp) in &stamps {
        assert_eq!(
            known_line_count(path, *stamp, Some(&store)),
            Some(1),
            "this process indexes {}",
            path.display()
        );
        evict_path(path);
    }

    let fresh = LocalIndexStore::new(index_root);
    assert_eq!(known_line_count(&clean, stamps[1].1, Some(&fresh)), Some(1));
    assert_eq!(
        known_line_count(&secret, stamps[0].1, Some(&fresh)),
        None,
        "no filter of the secret's text is kept on disk"
    );
}

/// Bytes of the `.pack` shards under `root`.
fn pack_bytes(root: &Path) -> u64 {
    let mut total = 0;
    for workspace in std::fs::read_dir(root).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(workspace.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if file.path().extension().is_some_and(|ext| ext == "pack") {
                total += file.metadata().map_or(0, |meta| meta.len());
            }
        }
    }
    total
}

/// The byte budget holds at write time, not only at the daily sweep: a
/// flush that takes the index past it evicts the oldest packs, by bytes, and
/// keeps the pack it just wrote.
#[test]
fn a_flush_past_the_byte_budget_evicts_the_oldest_packs() {
    let temp = tempfile::tempdir().expect("temp");
    let index_root = temp.path().join("home/cache/local-index");
    let workspace = |idx: usize| {
        let ws = temp.path().join(format!("ws{idx}"));
        std::fs::create_dir_all(ws.join(".git")).expect("git");
        std::fs::create_dir_all(ws.join("src")).expect("src");
        let file = ws.join("src/lib.rs");
        std::fs::write(&file, "pub fn budget_target() {}\n").expect("write");
        (ws, file)
    };
    // One pack's bytes, from a store with room for everything.
    let probe = LocalIndexStore::new(temp.path().join("probe-index"));
    let (_, file) = workspace(0);
    probe.record_file(&file, entry("lib.rs", 1, 101));
    probe.flush();
    let one_pack = pack_bytes(&temp.path().join("probe-index"));
    assert!(one_pack > 0);

    let budget = 2 * one_pack + one_pack / 2;
    let store = LocalIndexStore::with_max_bytes(index_root.clone(), budget);
    let base = SystemTime::now();
    let mut packs = Vec::new();
    for idx in 0..6 {
        let (ws, file) = workspace(idx);
        let seed = u64::try_from(idx + 1).expect("seed");
        store.record_file(&file, entry("lib.rs", seed, 101));
        store.flush();
        let pack = store.pack_path(&store.coord_for_dir(&ws.join("src")));
        assert!(pack.is_file(), "the pack just written stays");
        // Each pack older than the next one written.
        std::fs::File::options()
            .write(true)
            .open(&pack)
            .expect("open pack")
            .set_modified(base - Duration::from_secs(u64::try_from(600 - idx * 60).expect("secs")))
            .expect("set mtime");
        packs.push(pack);
        let total = pack_bytes(&index_root);
        assert!(total <= budget, "after write {idx}: {total} > {budget}");
    }
    assert!(packs[5].is_file());
    assert!(!packs[0].is_file(), "the oldest pack went first");
}

/// After a restart a pack is read from disk once per process: later
/// searches of its subtree, and a flush of entries they recorded in between,
/// reuse what the first read hydrated.
#[test]
fn a_pack_is_read_once_per_process_across_searches_and_flushes() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(ws.path().join(".git")).expect(".git");
    let dir = ws.path().join("src");
    std::fs::create_dir_all(&dir).expect("src");
    let (first, second) = (dir.join("a.rs"), dir.join("b.rs"));
    let index = home.path().join("cache/local-index");
    let writer = LocalIndexStore::new(index.clone());
    writer.record_file(&first, entry("a.rs", 1, 101));
    writer.flush();
    evict_path(&first);

    let restarted = LocalIndexStore::new(index);
    for search in 0..3u64 {
        restarted.ensure_directory_loaded(&dir);
        assert_eq!(
            known_line_count(&first, stamp(1), Some(&restarted)),
            Some(101)
        );
        restarted.record_file(&second, entry("b.rs", 2 + search, 202));
        restarted.flush();
    }
    assert_eq!(restarted.pack_disk_reads(), 1, "one read of the pack");
}

#[test]
fn dir_coords_proof_invalidates_when_git_marker_appears_and_busy_flush_requeues_dirty() {
    let temp = tempfile::tempdir().expect("temp");
    let index_root = temp.path().join("home/cache/local-index");
    let store = LocalIndexStore::new(index_root);

    // 1. Start with a loose directory (no .git), record coord, then create .git
    //    and verify dir_coords Proof invalidates to the new workspace coordinate.
    let project = temp.path().join("project");
    let src = project.join("src");
    std::fs::create_dir_all(&src).expect("src");
    let loose_coord = store.coord_for_dir(&src);
    std::fs::create_dir_all(project.join(".git")).expect(".git");
    let repo_coord = store.coord_for_dir(&src);
    assert_ne!(
        loose_coord.workspace_id, repo_coord.workspace_id,
        "creating .git must invalidate cached dir_coords via Proof"
    );

    // 2. Hold the bucket's pack lock so flush hits LockError::Busy, and verify
    //    drained dirty entries are re-queued and persisted on the next flush.
    let file = src.join("busy.rs");
    std::fs::write(&file, "pub fn busy() {}\n").expect("write");
    store.record_file(&file, entry("busy.rs", 77, 17));
    let lock_path = store.lock_path(&repo_coord);
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent).expect("parent");
    }
    let held = super::try_lock_existing_or_create(&lock_path).expect("hold pack lock");
    store.flush();
    assert!(
        !store.pack_path(&repo_coord).is_file(),
        "locked bucket must not write while busy"
    );
    drop(held);
    store.flush();
    assert!(
        store.pack_path(&repo_coord).is_file(),
        "re-queued dirty entries must flush once lock is released"
    );
}

#[test]
fn selective_eviction_preserves_surviving_hydrated_packs() {
    let temp = tempfile::tempdir().expect("temp");
    let index_root = temp.path().join("home/cache/local-index");
    let store = LocalIndexStore::new(index_root);
    let mut coords = Vec::new();
    for idx in 0..2usize {
        let ws = temp.path().join(format!("ws_sel_{idx}"));
        std::fs::create_dir_all(ws.join(".git")).expect("git");
        let dir = ws.join("src");
        std::fs::create_dir_all(&dir).expect("src");
        let file = dir.join("lib.rs");
        std::fs::write(&file, "pub fn sel() {}\n").expect("write");
        store.record_file(&file, entry("lib.rs", idx as u64 + 1, 10));
        store.flush();
        let coord = store.coord_for_dir(&dir);
        store.ensure_directory_loaded(&dir);
        coords.push(coord);
    }
    let evicted = store.pack_path(&coords[0]);
    store.evict_hydrated_paths(&[evicted]);
    assert!(
        store.hydrated_packs.get(&coords[0]).is_none(),
        "evicted pack coord must be dropped from hydrated_packs"
    );
    assert!(
        store.hydrated_packs.get(&coords[1]).is_some(),
        "non-evicted sibling pack coord must remain hydrated"
    );
}

#[test]
fn thread_local_dir_coord_avoids_repeated_proof_checks_and_invalidates_on_flush_or_reset() {
    use octocode_engine::search::trigram_index::enter_coord_scope;

    let temp = tempfile::tempdir().expect("temp");
    let ws = temp.path().join("ws_tl");
    std::fs::create_dir_all(ws.join(".git")).expect("git");
    let src = ws.join("src");
    std::fs::create_dir_all(&src).expect("src");

    let store = LocalIndexStore::new(temp.path().join("home/cache/local-index"));

    // Outside a query scope (scope == 0), LAST_DIR_COORD is never used across requests.
    let c0 = store.coord_for_dir(&src);
    assert_eq!(store.proof_checks(), 0);
    let _ = store.coord_for_dir(&src);
    assert_eq!(
        store.proof_checks(),
        1,
        "outside an active query scope, Proof::holds() must run fresh"
    );

    // Inside a query scope, repeated per-file calls hit LAST_DIR_COORD with
    // at most one Proof::holds() verification for the entire query.
    let scope1 = enter_coord_scope();
    let _ = store.coord_for_dir(&src);
    assert_eq!(store.proof_checks(), 2);
    for i in 0..100usize {
        let f = src.join(format!("f_{i}.rs"));
        store.record_file(&f, entry(&format!("f_{i}.rs"), i as u64 + 1, 5));
    }
    assert_eq!(
        store.proof_checks(),
        2,
        "thread-local LAST_DIR_COORD must avoid per-file Proof::holds() checks within a query"
    );

    // Flushing bumps coord_epoch so the next lookup re-verifies Proof::holds() once.
    store.flush();
    let c1 = store.coord_for_dir(&src);
    assert_eq!(c0, c1);
    assert_eq!(
        store.proof_checks(),
        3,
        "flush must bump coord_epoch and trigger one Proof::holds() re-verification"
    );
    // Subsequent calls in the same scope hit the refreshed cache again.
    let _ = store.coord_for_dir(&src);
    assert_eq!(store.proof_checks(), 3);

    // Ending the scope and entering a new query scope re-verifies Proof::holds()
    // so long-lived servers never retain stale coords across requests.
    drop(scope1);
    let _scope2 = enter_coord_scope();
    let _ = store.coord_for_dir(&src);
    assert_eq!(
        store.proof_checks(),
        4,
        "a new query scope must re-verify Proof::holds()"
    );

    // Cache bypass must skip LAST_DIR_COORD immediately even inside a warm scope:
    // verify by creating a nested `.git` inside `src` and confirming bypass
    // computes the fresh workspace_id rather than returning the cached `c0`.
    std::fs::create_dir_all(src.join(".git")).expect("nested .git");
    let bypassed = octocode_io::memo::with_cache_bypass(true, || store.coord_for_dir(&src));
    assert_ne!(
        bypassed.workspace_id, c0.workspace_id,
        "under cache bypass, LAST_DIR_COORD must be skipped and fresh coord computed"
    );
    std::fs::remove_dir(src.join(".git")).expect("remove nested .git");

    // Reset clears dir_coords and bumps coord_epoch.
    store.reset();
    let _ = store.coord_for_dir(&src);
    assert_eq!(
        store.proof_checks(),
        4,
        "after reset, dir_coords miss recomputes without hitting stale thread-local coord"
    );
}
