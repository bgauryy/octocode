use super::*;
use crate::cache::disk::DiskHeader;
#[cfg(unix)]
use crate::cache::disk::now_unix;

#[test]
fn disk_tier_keeps_immutable_entries_and_expires_volatile_ones() {
    let dir = tempfile::tempdir().unwrap();
    let writer = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    writer.put_confirmed(key("pinned", "x"), "body".into(), 4, CacheClass::Immutable);
    writer.put_confirmed(key("search", "x"), "page".into(), 4, volatile(60));
    // A day later, in a new process.
    age_disk_entries(dir.path(), 86_400);
    let reader = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    let pinned = reader.get(&key("pinned", "x")).expect("immutable survives");
    assert_eq!(*pinned.value, "body");
    assert!(reader.get(&key("search", "x")).is_none());
    assert_eq!(
        entry_files(dir.path()).len(),
        1,
        "the expired file is removed"
    );
    // No duplicate memory copy can revive deleted retained state.
    for file in entry_files(dir.path()) {
        fs::remove_file(file).unwrap();
    }
    assert!(reader.get(&key("pinned", "x")).is_none());
}

/// Expiry needs only the entry header: decoding a large expired value must
/// not allocate a body the reader immediately discards. Live corrupt bodies
/// still go through the codec and are removed when decoding fails.
#[test]
fn expired_entries_are_rejected_before_decoding_their_values() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DECODES: AtomicUsize = AtomicUsize::new(0);
    struct Counted;
    impl DiskCodec<String> for Counted {
        fn encode(value: &String, limit: u64) -> Option<Vec<u8>> {
            JsonCodec::encode(value, limit)
        }

        fn decode(bytes: &[u8], limit: u64) -> Option<String> {
            DECODES.fetch_add(1, Ordering::SeqCst);
            JsonCodec::decode(bytes, limit)
        }
    }

    let dir = tempfile::tempdir().expect("cache directory");
    let store = Store::<String, Counted>::new(CacheConfig::derived(), Some(dir.path().into()));
    for (name, class) in [
        ("volatile", volatile(60)),
        (
            "idle",
            CacheClass::Idle {
                ttl: Duration::from_secs(60),
            },
        ),
    ] {
        assert!(
            store
                .put_confirmed(key(name, "x"), "body".repeat(1024), 4096, class)
                .1
        );
    }
    age_disk_entries(dir.path(), 86_400);
    let old = std::time::SystemTime::now() - Duration::from_secs(86_400);
    for file in entry_files(dir.path()) {
        fs::File::options()
            .write(true)
            .open(file)
            .expect("entry")
            .set_modified(old)
            .expect("age idle entry");
    }
    assert!(store.get(&key("volatile", "x")).is_none());
    assert!(store.get(&key("idle", "x")).is_none());
    assert_eq!(
        DECODES.load(Ordering::SeqCst),
        0,
        "expired values are never decoded"
    );
    assert!(entry_files(dir.path()).is_empty());

    let live = key("live", "x");
    assert!(
        store
            .put_confirmed(live.clone(), "body".into(), 4, CacheClass::Immutable)
            .1
    );
    // Cold read (after clearing L1 populated by write-through) decodes once from disk.
    store.clear_memory();
    assert_eq!(store.get(&live).expect("live value").value.as_str(), "body");
    assert_eq!(DECODES.load(Ordering::SeqCst), 1);
    let file = store.disk.as_ref().expect("disk store").file(&live);
    let before_corrupt = DECODES.load(Ordering::SeqCst);
    let bytes = fs::read(&file).expect("live entry");
    let (header, _) = DiskHeader::split(&bytes).expect("header");
    let mut corrupt = serde_json::to_vec(&header).expect("header bytes");
    corrupt.extend_from_slice(b"\ninvalid JSON body");
    fs::write(&file, corrupt).expect("corrupt value");
    assert!(store.get(&live).is_none());
    assert!(DECODES.load(Ordering::SeqCst) > before_corrupt);
    assert!(!file.exists(), "a live corrupt body is still evicted");
}

#[test]
fn disk_tier_is_byte_bounded_least_recently_used_first() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    store.put_confirmed(key("old", "x"), "a".repeat(100), 100, CacheClass::Immutable);
    store.put_confirmed(key("new", "x"), "b".repeat(100), 100, CacheClass::Immutable);
    let disk = store.disk.as_ref().unwrap();
    let older = disk.file(&key("old", "x"));
    fs::File::options()
        .write(true)
        .open(&older)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let newer = disk.file(&key("new", "x"));
    disk.prune(fs::metadata(&newer).unwrap().len());
    assert!(!older.exists());
    assert!(newer.exists());
    store.disk.as_ref().unwrap().prune(0);
    assert!(entry_files(dir.path()).is_empty());
}

/// A crash between the temp write and the rename leaves `.tmp` files; prune
/// sweeps old ones and never touches a write that may still be in flight.
#[test]
fn prune_sweeps_orphaned_temporary_files_but_not_fresh_ones() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    let orphan = dir.path().join(".abc.entry-0011.tmp");
    let fresh = dir.path().join(".def.entry-0022.tmp");
    fs::write(&orphan, b"partial").unwrap();
    fs::write(&fresh, b"in flight").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
    fs::File::options()
        .write(true)
        .open(&orphan)
        .unwrap()
        .set_modified(old)
        .unwrap();
    store.disk.as_ref().unwrap().prune(u64::MAX);
    assert!(
        !orphan.exists(),
        "an hour-old temp file is a crash leftover"
    );
    assert!(fresh.exists(), "a fresh temp file may be a write in flight");
}

#[test]
fn corrupt_files_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    store.put_confirmed(key("b", "x"), 2, 4, CacheClass::Immutable);
    for file in entry_files(dir.path()) {
        fs::write(&file, b"corrupt").unwrap();
    }
    let reader = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert!(reader.get(&key("b", "x")).is_none());
    assert!(entry_files(dir.path()).is_empty());
}

/// A read that fails for an environmental reason (no permission, too many
/// open files) is a miss, not a reason to delete a healthy entry.
#[cfg(unix)]
#[test]
fn a_transient_read_failure_keeps_the_entry() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    store.put_confirmed(key("b", "x"), 2, 4, CacheClass::Immutable);
    let file = entry_files(dir.path()).pop().unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    let reader = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert!(
        reader.get(&key("b", "x")).is_none(),
        "an unreadable entry is a miss"
    );
    assert!(
        file.exists(),
        "a healthy entry survives a transient failure"
    );
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let healed = Store::<u32>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert!(
        healed.get(&key("b", "x")).is_some(),
        "the entry serves again once readable"
    );
}

#[cfg(unix)]
#[test]
fn disk_entries_are_owner_only_and_oversized_values_skip_disk() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("tmp").join("response");
    let store = Store::<String>::new(CacheConfig { disk_bytes: 1024 }, Some(dir.clone()));
    store.put_confirmed(key("a", "x"), "private".into(), 7, CacheClass::Immutable);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    let files = entry_files(&dir);
    assert_eq!(files.len(), 1);
    assert_eq!(mode(&files[0]), 0o600);
    store.put_confirmed(
        key("large", "x"),
        "x".repeat(4096),
        4096,
        CacheClass::Immutable,
    );
    assert_eq!(entry_files(&dir).len(), 1);
}

/// A disk entry the store did not write as a regular file within its entry
/// bound is a miss and is evicted: a FIFO answers at once (never blocks), an
/// oversized entry is never loaded, and a symlink is never followed.
#[cfg(unix)]
#[test]
fn disk_entries_that_are_not_bounded_regular_files_are_evicted_misses() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig { disk_bytes: 256 };
    let store = std::sync::Arc::new(Store::<String>::new(
        config.clone(),
        Some(dir.path().join("store")),
    ));
    let disk = store.disk.as_ref().unwrap();
    let entry = |value: &str| {
        let mut bytes = serde_json::to_vec(&DiskHeader {
            class: CacheClass::Immutable,
            stored_at_unix: now_unix(),
        })
        .unwrap();
        bytes.push(b'\n');
        bytes.extend_from_slice(&serde_json::to_vec(value).unwrap());
        bytes
    };

    let fifo = disk.file(&key("fifo", "x"));
    fs::create_dir_all(fifo.parent().unwrap()).unwrap();
    crate::test_support::make_fifo(&fifo);
    let (sender, receiver) = std::sync::mpsc::channel();
    let reader = std::sync::Arc::clone(&store);
    std::thread::spawn(move || {
        let _ = sender.send(reader.get(&key("fifo", "x")).is_none());
    });
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)),
        Ok(true),
        "a FIFO entry must be an immediate miss"
    );
    assert!(fs::symlink_metadata(&fifo).is_err(), "FIFO evicted");

    let oversized = disk.file(&key("oversized", "x"));
    fs::write(&oversized, entry(&"x".repeat(1024))).unwrap();
    assert!(store.get(&key("oversized", "x")).is_none());
    assert!(!oversized.exists(), "oversized entry evicted");

    let target = dir.path().join("elsewhere.entry");
    fs::write(&target, entry("planted")).unwrap();
    let link = disk.file(&key("link", "x"));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(store.get(&key("link", "x")).is_none());
    assert!(fs::symlink_metadata(&link).is_err(), "symlink evicted");
    assert!(target.exists(), "the link target is left alone");

    let regular = disk.file(&key("regular", "x"));
    fs::write(&regular, entry("kept")).unwrap();
    assert_eq!(
        store
            .get(&key("regular", "x"))
            .map(|hit| (*hit.value).clone()),
        Some("kept".to_owned())
    );
}

/// A prune deletes entries past their TTL first, whatever the budget: an
/// expired `Volatile` entry never waits for the byte cap. It reads only each
/// entry's header; live and immutable entries stay.
#[test]
fn prune_removes_expired_entries_before_any_live_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    store.put_confirmed(key("short", "x"), "x".repeat(4096), 4096, volatile(60));
    age_disk_entries(dir.path(), 120);
    store.put_confirmed(key("pinned", "x"), "p".into(), 1, CacheClass::Immutable);
    store.put_confirmed(key("live", "x"), "l".into(), 1, volatile(600));
    store.disk.as_ref().unwrap().prune(u64::MAX);
    assert_eq!(
        entry_files(dir.path()).len(),
        2,
        "only the expired entry goes"
    );
    let reader = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert!(reader.get(&key("pinned", "x")).is_some());
    assert!(reader.get(&key("live", "x")).is_some());
    assert!(reader.get(&key("short", "x")).is_none());
}

#[test]
fn confirmed_retention_requires_capacity_and_every_configured_tier() {
    // A refused write raises a notice; outside a scope it reaches every live
    // scope, other tests' calls included.
    let call = octocode_io::notice::Scope::default();
    let _in_call = call.enter();
    let config = CacheConfig { disk_bytes: 4096 };
    let memory = Store::<String>::new(config.clone(), None);
    assert!(
        memory
            .put_confirmed(key("fits", "x"), "value".into(), 5, volatile(120))
            .1
    );
    assert!(
        !memory
            .put_confirmed(
                key("oversize", "x"),
                "large".into(),
                octocode_engine::memory::MEMORY.limit() + 1,
                volatile(120)
            )
            .1
    );
    assert!(memory.get(&key("oversize", "x")).is_none());
    let root = tempfile::tempdir().unwrap();
    let blocked = root.path().join("blocked");
    fs::write(&blocked, b"a file cannot hold cache entries").unwrap();
    let failed_disk = Store::<String>::new(config.clone(), Some(blocked));
    assert!(
        !failed_disk
            .put_confirmed(key("disk-failure", "x"), "value".into(), 5, volatile(120))
            .1
    );
    let dir = root.path().join("working");
    let disk = Store::<String>::new(config.clone(), Some(dir.clone()));
    assert!(
        disk.put_confirmed(key("saved", "x"), "value".to_owned(), 5, volatile(120))
            .1
    );
    assert!(
        !disk
            .put_confirmed(key("big", "x"), "x".repeat(4096), 4096, volatile(120))
            .1,
        "an entry over the disk budget is refused"
    );
    let reopened = Store::<String>::new(config, Some(dir.clone()));
    assert_eq!(
        reopened.get(&key("saved", "x")).unwrap().value.as_str(),
        "value"
    );
    age_disk_entries(&dir, 121);
    reopened.clear_memory();
    assert!(reopened.get(&key("saved", "x")).is_none());
}

/// Reads in one process (memory hits included) restart an idle entry's
/// lifetime on disk, so another process or a restart finds it alive; an
/// entry unused for its lifetime is gone from disk too.
#[test]
fn idle_entries_on_disk_count_age_from_their_last_read() {
    let ttl = Duration::from_millis(600);
    let dir = tempfile::tempdir().unwrap();
    let writer = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    writer.put_confirmed(key("walk", "x"), "page".into(), 4, CacheClass::Idle { ttl });
    for _ in 0..3 {
        std::thread::sleep(ttl / 2);
        assert!(writer.get(&key("walk", "x")).is_some(), "a memory hit");
    }
    let restarted = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert_eq!(
        restarted
            .get(&key("walk", "x"))
            .map(|hit| (*hit.value).clone()),
        Some("page".to_owned()),
        "the memory reads kept the disk entry alive"
    );
    std::thread::sleep(ttl + ttl / 4);
    let later = Store::<String>::new(CacheConfig::derived(), Some(dir.path().into()));
    assert!(
        later.get(&key("walk", "x")).is_none(),
        "unused for its lifetime"
    );
    assert!(
        entry_files(dir.path()).is_empty(),
        "the expired file is removed"
    );
}

/// A read just after the entry's last use writes nothing; one past a share of
/// its lifetime records the use, so an entry in use stays alive.
#[test]
fn an_idle_entry_records_a_read_only_once_it_has_aged() {
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().expect("dir");
    let store: Store<String> = Store::new(CacheConfig::derived(), Some(dir.path().to_owned()));
    let ttl = Duration::from_secs(64 * 60);
    store.put_confirmed(key("walk", "x"), "page".into(), 4, CacheClass::Idle { ttl });
    let file = std::fs::read_dir(dir.path())
        .expect("entries")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "entry"))
        .expect("entry file");
    let set_age = |age: Duration| {
        let writer = std::fs::File::options()
            .write(true)
            .open(&file)
            .expect("open");
        writer.set_modified(SystemTime::now() - age).expect("set");
    };
    let modified = || {
        std::fs::metadata(&file)
            .and_then(|meta| meta.modified())
            .expect("mtime")
    };
    set_age(ttl / 128);
    let before = modified();
    assert!(store.get(&key("walk", "x")).is_some());
    assert_eq!(modified(), before, "a hot read writes nothing");
    set_age(ttl / 32);
    let aged = modified();
    assert!(store.get(&key("walk", "x")).is_some());
    assert!(modified() > aged, "an aged read restarts the lifetime");
}

/// RV-CLS F3: a refresh of an `Idle` entry unused past its lifetime restarts
/// nothing (`Disk::touch`): it reports the entry gone, and a later process
/// misses it, instead of the touch serving it again until a scan removes it.
#[test]
fn refreshing_an_expired_idle_entry_restarts_nothing() {
    use std::time::{Duration, SystemTime};
    let dir = tempfile::tempdir().expect("dir");
    let store: Store<String> = Store::new(CacheConfig::derived(), Some(dir.path().to_owned()));
    let ttl = Duration::from_secs(60);
    store.put_confirmed(key("plan", "x"), "plan".into(), 4, CacheClass::Idle { ttl });
    let file = store.disk.as_ref().expect("disk").file(&key("plan", "x"));
    std::fs::File::options()
        .write(true)
        .open(&file)
        .expect("open")
        .set_modified(SystemTime::now() - 2 * ttl)
        .expect("age the entry past its lifetime");
    assert!(
        !store.refresh(&key("plan", "x")),
        "an expired entry is gone"
    );
    let later = Store::<String>::new(CacheConfig::derived(), Some(dir.path().to_owned()));
    assert!(
        later.get(&key("plan", "x")).is_none(),
        "the refresh did not revive it"
    );
}

/// A reader of an old corrupt file must not unlink a new atomic publication.
#[test]
fn invalid_old_disk_read_preserves_a_replacement() {
    use std::cell::RefCell;
    thread_local! {
        static REPLACE: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
    }
    struct Replacing;
    impl DiskCodec<u32> for Replacing {
        fn encode(value: &u32, limit: u64) -> Option<Vec<u8>> {
            JsonCodec::encode(value, limit)
        }
        fn decode(bytes: &[u8], limit: u64) -> Option<u32> {
            if bytes == b"corrupt" {
                let replace = REPLACE.with(|hook| hook.borrow_mut().take());
                if let Some(replace) = replace {
                    replace();
                }
                return None;
            }
            JsonCodec::decode(bytes, limit)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::<u32, Replacing>::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
    ));
    let entry = key("replaced", "x");
    store.put_confirmed(entry.clone(), 1, 4, CacheClass::Immutable);
    let path = store.disk.as_ref().unwrap().file(&entry);
    let bytes = fs::read(&path).unwrap();
    let (header, _) = crate::cache::disk::DiskHeader::split(&bytes).unwrap();
    let mut bytes = serde_json::to_vec(&header).unwrap();
    bytes.extend_from_slice(b"\ncorrupt");
    fs::write(&path, bytes).unwrap();
    let writer = Arc::clone(&store);
    let replacement_key = entry.clone();
    REPLACE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            assert!(
                writer
                    .put_confirmed(replacement_key, 2, 4, CacheClass::Immutable)
                    .1
            );
        }));
    });
    assert!(store.get(&entry).is_none());
    assert!(
        path.exists(),
        "old read must preserve the freshly published entry"
    );
    assert_eq!(*store.get(&entry).unwrap().value, 2);
}

#[test]
fn stamp_validated_hits_skip_file_reads_while_authoritative_disk_reads_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let stamped = Store::<String>::new_with_tier(
        CacheConfig::derived(),
        Some(dir.path().into()),
        TierPolicy::StampValidated,
    );
    let peer = Store::<String>::new_with_tier(
        CacheConfig::derived(),
        Some(dir.path().into()),
        TierPolicy::AuthoritativeDisk,
    );
    let k = key("stamped", "x");
    assert!(
        stamped
            .put_confirmed(k.clone(), "v1".into(), 2, CacheClass::Immutable)
            .1
    );

    // Cold read populates L1 (`1` disk read).
    assert_eq!(stamped.get(&k).unwrap().value.as_str(), "v1");
    let before = crate::cache::ENTRY_READS.with(std::cell::Cell::get);
    for _ in 0..10 {
        assert_eq!(stamped.get(&k).unwrap().value.as_str(), "v1");
    }
    assert_eq!(
        crate::cache::ENTRY_READS.with(std::cell::Cell::get) - before,
        0,
        "warm StampValidated reads perform 0 open+read+decode passes"
    );

    // Peer atomic replacement changes file stamp -> L1 invalidates in 1 lstat.
    assert!(
        peer.put_confirmed(k.clone(), "v2".into(), 2, CacheClass::Immutable)
            .1
    );
    assert_eq!(stamped.get(&k).unwrap().value.as_str(), "v2");

    // AuthoritativeDisk always reads disk (`2` reads for `2` calls).
    let auth_before = crate::cache::ENTRY_READS.with(std::cell::Cell::get);
    assert_eq!(peer.get(&k).unwrap().value.as_str(), "v2");
    assert_eq!(peer.get(&k).unwrap().value.as_str(), "v2");
    assert_eq!(
        crate::cache::ENTRY_READS.with(std::cell::Cell::get) - auth_before,
        2
    );
}

#[test]
fn stamp_validated_populates_l1_on_write_and_throttles_fresh_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::<String>::new_with_tier(
        CacheConfig::derived(),
        Some(dir.path().into()),
        TierPolicy::StampValidated,
    );
    let k = key("write-through", "page-2");
    let reads_before = crate::cache::ENTRY_READS.with(std::cell::Cell::get);
    let headers_before = crate::cache::disk::HEADER_OPENS.with(std::cell::Cell::get);
    assert!(
        store
            .put_confirmed(
                k.clone(),
                "payload".into(),
                7,
                CacheClass::Idle {
                    ttl: Duration::from_secs(600),
                },
            )
            .1
    );
    // First read immediately after write hits L1 with zero disk reads.
    assert_eq!(store.get(&k).unwrap().value.as_str(), "payload");
    assert_eq!(
        crate::cache::ENTRY_READS.with(std::cell::Cell::get) - reads_before,
        0,
        "StampValidated put must populate L1 so first get does 0 disk reads"
    );
    // Fresh idle refresh skips disk header open + futimens.
    assert!(store.refresh(&k));
    assert_eq!(
        crate::cache::disk::HEADER_OPENS.with(std::cell::Cell::get) - headers_before,
        0,
        "fresh L1 idle refresh must skip disk header open"
    );
}
