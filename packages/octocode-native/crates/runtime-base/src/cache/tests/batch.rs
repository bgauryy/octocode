//! Entries of several stores sharing one directory, kept as one batch: one
//! hold of the lock, one reservation, renames in order, never past the budget.
use super::*;

/// The bytes the entry files under `dir` hold.
fn bytes(dir: &Path) -> u64 {
    entry_files(dir)
        .iter()
        .map(|path| fs::metadata(path).unwrap().len())
        .sum()
}

/// The bytes the store at `dir` has reserved.
fn reserved(dir: &Path) -> u64 {
    let capacity: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join(".capacity")).unwrap()).unwrap();
    capacity["used"].as_u64().unwrap()
}

fn reservations() -> usize {
    RESERVATIONS.with(std::cell::Cell::get)
}

/// Whether `dir` holds a temp file a write left behind.
fn temp_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "tmp"))
        .count()
}

#[test]
fn entries_of_stores_sharing_a_directory_take_one_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig {
        disk_bytes: 1 << 20,
    };
    let texts = Store::<String>::new(config.clone(), Some(dir.path().into()));
    let counts = Store::<u64, CompressedCodec>::new(config, Some(dir.path().into()));
    let before = reservations();
    let mut batch = Batch::default();
    texts.stage(
        &mut batch,
        key("a", "s"),
        "a".repeat(100),
        100,
        CacheClass::Immutable,
    );
    counts.stage(&mut batch, key("n", "s"), 7, 8, CacheClass::Immutable);
    texts.stage(
        &mut batch,
        key("b", "s"),
        "b".repeat(50),
        50,
        CacheClass::Immutable,
    );
    assert!(batch.publish());
    assert_eq!(reservations() - before, 1);
    assert_eq!(
        texts.get(&key("a", "s")).unwrap().value.as_str(),
        "a".repeat(100)
    );
    assert_eq!(
        texts.get(&key("b", "s")).unwrap().value.as_str(),
        "b".repeat(50)
    );
    assert_eq!(*counts.get(&key("n", "s")).unwrap().value, 7);
    assert_eq!(reserved(dir.path()), bytes(dir.path()));
    assert_eq!(temp_files(dir.path()), 0);
}

#[test]
fn every_batch_obeys_the_byte_budget() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig { disk_bytes: 2048 };
    let stores: Vec<_> = (0..2)
        .map(|_| Store::<String>::new(config.clone(), Some(dir.path().into())))
        .collect();
    for round in 0..60 {
        let mut batch = Batch::default();
        for part in 0..3 {
            let size = 100 + (round * 37 + part * 91) % 400;
            stores[part % 2].stage(
                &mut batch,
                key(&format!("{round}-{part}"), "s"),
                "x".repeat(size),
                size,
                CacheClass::Immutable,
            );
        }
        assert!(batch.publish(), "round {round} fits once older entries go");
        assert!(
            bytes(dir.path()) <= config.disk_bytes,
            "round {round} exceeded the budget"
        );
        assert!(reserved(dir.path()) >= bytes(dir.path()), "round {round}");
    }
}

#[test]
fn a_batch_over_the_budget_or_with_a_refused_entry_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig { disk_bytes: 1024 };
    let store = Store::<String>::new(config, Some(dir.path().into()));
    // Each fits alone; together they do not.
    let mut batch = Batch::default();
    for name in ["a", "b", "c"] {
        store.stage(
            &mut batch,
            key(name, "s"),
            "x".repeat(400),
            400,
            CacheClass::Immutable,
        );
    }
    assert!(!batch.publish());
    // An entry the store would refuse refuses the rest with it.
    let mut batch = Batch::default();
    store.stage(
        &mut batch,
        key("d", "s"),
        "d".into(),
        1,
        CacheClass::Immutable,
    );
    store.stage(
        &mut batch,
        key("e", "s"),
        "e".repeat(2000),
        2000,
        CacheClass::Immutable,
    );
    assert!(!batch.publish());
    for name in ["a", "b", "c", "d", "e"] {
        assert!(store.get(&key(name, "s")).is_none(), "{name}");
    }
    assert_eq!(bytes(dir.path()), 0);
    assert_eq!(temp_files(dir.path()), 0);
}

/// A rename that fails part-way publishes the entries before it, reports the
/// batch not kept, and leaves the store's accounting over what it holds,
/// never under, until its next scan counts it again.
#[test]
fn a_batch_torn_by_a_failed_rename_overcounts_until_the_next_scan() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig {
        disk_bytes: 1 << 20,
    };
    let store = Store::<String>::new(config, Some(dir.path().into()));
    let mut batch = Batch::default();
    store.stage(
        &mut batch,
        key("first", "s"),
        "f".repeat(300),
        300,
        CacheClass::Immutable,
    );
    store.stage(
        &mut batch,
        key("second", "s"),
        "s".repeat(300),
        300,
        CacheClass::Immutable,
    );
    fs::remove_file(batch.staged_temp(1).unwrap()).unwrap();
    assert!(!batch.publish());
    assert!(store.get(&key("first", "s")).is_some());
    assert!(store.get(&key("second", "s")).is_none());
    assert!(reserved(dir.path()) > bytes(dir.path()));
    Disk::new(dir.path().into()).prune(1 << 20);
    assert_eq!(reserved(dir.path()), bytes(dir.path()));
}

/// A store in memory keeps its entry only when the batch is kept.
#[test]
fn a_memory_store_keeps_its_entry_with_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let config = CacheConfig { disk_bytes: 1024 };
    let on_disk = Store::<String>::new(config.clone(), Some(dir.path().into()));
    let in_memory = Store::<String>::new(config, None);
    let mut kept = Batch::default();
    in_memory.stage(
        &mut kept,
        key("m", "s"),
        "m".into(),
        1,
        CacheClass::Immutable,
    );
    on_disk.stage(
        &mut kept,
        key("d", "s"),
        "d".into(),
        1,
        CacheClass::Immutable,
    );
    assert!(kept.publish());
    assert!(in_memory.get(&key("m", "s")).is_some());
    let mut refused = Batch::default();
    in_memory.stage(
        &mut refused,
        key("n", "s"),
        "n".into(),
        1,
        CacheClass::Immutable,
    );
    on_disk.stage(
        &mut refused,
        key("big", "s"),
        "x".repeat(2000),
        2000,
        CacheClass::Immutable,
    );
    assert!(!refused.publish());
    assert!(in_memory.get(&key("n", "s")).is_none());
}
