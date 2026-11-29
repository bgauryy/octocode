use super::*;
use crate::cache::rows::{RowStore, RowWork};
use serde_json::{Value, json};

const ROWS: usize = 200;

/// A budget that makes a chunk about `per_chunk` rows of the rows below.
fn config(per_chunk: u64) -> CacheConfig {
    CacheConfig {
        disk_bytes: per_chunk * row_bytes() * 256,
    }
}

fn row(index: usize) -> Value {
    json!({"id": index, "text": "x".repeat(40)})
}

fn row_bytes() -> u64 {
    serde_json::to_vec(&row(10)).unwrap().len() as u64 + 1
}

fn rows() -> Vec<Value> {
    (0..ROWS).map(row).collect()
}

fn idle() -> CacheClass {
    CacheClass::Idle {
        ttl: Duration::from_secs(600),
    }
}

fn stores(per_chunk: u64) -> (tempfile::TempDir, RowStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = RowStore::new(config(per_chunk), Some(dir.path().into()));
    (dir, store)
}

#[test]
fn a_small_page_decodes_only_the_intersecting_chunks() {
    let (_dir, store) = stores(10);
    let set = rows();
    assert!(store.put(&key("set", "a"), &set, idle()));
    let page = store.window(&key("set", "a"), 95, 97).unwrap();
    assert_eq!((page.total, page.start), (ROWS, 95));
    assert_eq!(page.rows, set[95..97]);
    let work = store.work();
    assert!(work.chunks <= 2, "{work:?}");
    assert!(work.rows <= 2 * 12, "{work:?}");
    let whole = ROWS as u64 * row_bytes();
    assert!((work.bytes as u64) < whole / 4, "{work:?} of {whole}");
}

#[test]
fn walking_every_page_rebuilds_each_row_once() {
    for per_chunk in [5, 7, 10, 1000] {
        let (_dir, store) = stores(per_chunk);
        let set = rows();
        assert!(store.put(&key("set", "a"), &set, idle()));
        for limit in [1, 3, 25, 500] {
            let mut walked = Vec::new();
            let mut at = 0;
            loop {
                let page = store
                    .window(&key("set", "a"), at, at + limit)
                    .unwrap_or_else(|| panic!("chunk {per_chunk} limit {limit} at {at}"));
                assert_eq!(page.start, at.min(ROWS));
                walked.extend(page.rows);
                at += limit;
                if at >= ROWS {
                    break;
                }
            }
            assert_eq!(walked, set, "chunk {per_chunk} limit {limit}");
        }
    }
}

#[test]
fn windows_past_the_end_are_empty_and_decode_nothing() {
    let (_dir, store) = stores(10);
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    let page = store
        .window(&key("set", "a"), ROWS + 50, ROWS + 60)
        .unwrap();
    assert_eq!((page.total, page.start, page.rows.len()), (ROWS, ROWS, 0));
    let page = store.window(&key("set", "a"), 5, 5).unwrap();
    assert!(page.rows.is_empty());
    assert_eq!(store.work(), RowWork::default());
}

#[test]
fn an_empty_set_is_a_complete_set() {
    let (_dir, store) = stores(10);
    assert!(store.put(&key("none", "a"), &[], idle()));
    let page = store.window(&key("none", "a"), 0, 10).unwrap();
    assert_eq!((page.total, page.rows.len()), (0, 0));
}

#[test]
fn chunks_without_a_manifest_are_not_a_set() {
    let (dir, store) = stores(10);
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    // An interrupted publication: the manifest was never written.
    let manifest = Store::<Value>::new(config(10), Some(dir.path().into()));
    manifest.remove(&key("set", "a"));
    assert!(store.window(&key("set", "a"), 0, 1).is_none());
    // The writer that retries publishes the same chunks and a manifest.
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    assert_eq!(
        store.window(&key("set", "a"), 0, 1).unwrap().rows,
        rows()[..1]
    );
}

#[test]
fn a_lost_or_damaged_chunk_reads_as_absent_not_short() {
    let (dir, store) = stores(10);
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    let files = entry_files(dir.path());
    // Remove one entry that is not the manifest: some page needs it.
    let victim = files
        .iter()
        .find(|file| fs::read(file).unwrap().len() > 400)
        .unwrap();
    fs::remove_file(victim).unwrap();
    let mut absent = 0;
    for at in (0..ROWS).step_by(10) {
        if store.window(&key("set", "a"), at, at + 10).is_none() {
            absent += 1;
        }
    }
    assert!(absent > 0);
    // A damaged chunk: same length, other bytes.
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    for file in entry_files(dir.path()) {
        let mut bytes = fs::read(&file).unwrap();
        if bytes.len() > 400 {
            let last = bytes.len() - 3;
            bytes[last] = b'Z';
            fs::write(&file, bytes).unwrap();
        }
    }
    assert!(
        (0..ROWS)
            .step_by(10)
            .any(|at| store.window(&key("set", "a"), at, at + 10).is_none())
    );
}

#[test]
fn an_expired_set_is_absent() {
    let (dir, store) = stores(10);
    assert!(store.put(&key("set", "a"), &rows(), volatile(60)));
    age_disk_entries(dir.path(), 3600);
    assert!(store.window(&key("set", "a"), 0, 1).is_none());
}

#[test]
fn a_set_is_bound_to_its_scope() {
    let (_dir, store) = stores(10);
    assert!(store.put(&key("set", "a"), &rows(), idle()));
    assert!(store.window(&key("set", "b"), 0, 1).is_none());
    assert!(store.window(&key("other", "a"), 0, 1).is_none());
}

#[test]
fn an_oversized_row_stays_whole_and_a_set_over_the_budget_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = RowStore::new(CacheConfig { disk_bytes: 40_000 }, Some(dir.path().into()));
    let big = json!({"id": 1, "text": "y".repeat(5_000)});
    let set = vec![row(0), big.clone(), row(2)];
    assert!(store.put(&key("big", "a"), &set, idle()));
    let page = store.window(&key("big", "a"), 1, 2).unwrap();
    assert_eq!(page.rows, vec![big]);
    assert_eq!(store.work().rows, 1, "the big row is a chunk of its own");
    let too_big = vec![json!("z".repeat(50_000))];
    assert!(!store.put(&key("huge", "a"), &too_big, idle()));
    assert!(store.window(&key("huge", "a"), 0, 1).is_none());
    let many: Vec<Value> = (0..100).map(|_| json!("w".repeat(900))).collect();
    assert!(!store.put(&key("many", "a"), &many, idle()));
    assert!(store.window(&key("many", "a"), 0, 1).is_none());
}

#[test]
fn concurrent_readers_and_a_rewriting_writer_see_complete_sets() {
    let (dir, store) = stores(10);
    let set = rows();
    assert!(store.put(&key("set", "a"), &set, idle()));
    let store = std::sync::Arc::new(store);
    std::thread::scope(|scope| {
        for reader in 0..4usize {
            let store = store.clone();
            let set = &set;
            scope.spawn(move || {
                for round in 0..40usize {
                    let at = (reader * 37 + round * 11) % ROWS;
                    let page = store.window(&key("set", "a"), at, at + 5).unwrap();
                    assert_eq!(page.rows, set[at..(at + 5).min(ROWS)]);
                }
            });
        }
        let writer = store.clone();
        let set = &set;
        scope.spawn(move || {
            for _ in 0..10 {
                assert!(writer.put(&key("set", "a"), set, idle()));
            }
        });
    });
    drop(dir);
}

#[test]
fn memory_mode_pages_by_chunk_too() {
    let store = RowStore::new(config(10), None);
    let set = rows();
    assert!(store.put(&key("set", "a"), &set, idle()));
    assert_eq!(
        store.window(&key("set", "a"), 150, 152).unwrap().rows,
        set[150..152]
    );
    assert!(store.work().chunks <= 2);
    store.clear_memory();
    assert!(store.window(&key("set", "a"), 0, 1).is_none());
}
