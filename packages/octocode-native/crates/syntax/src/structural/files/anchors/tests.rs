use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::*;
use octocode_engine::search::trigram_index::{
    IndexPersistence, PersistedFileIndex, hydrate_directory_entries,
};
use octocode_engine::stamp::SourceStamp;

#[derive(Debug, Default)]
struct FakeIndexStore {
    persisted: Mutex<std::collections::HashMap<PathBuf, Vec<PersistedFileIndex>>>,
    loads: std::sync::atomic::AtomicUsize,
    /// A read of every file redacts some of it.
    redacts: bool,
}

impl IndexPersistence for FakeIndexStore {
    fn ensure_directory_loaded(&self, parent_dir: &Path) {
        self.loads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(entries) = self
            .persisted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(parent_dir)
            .cloned()
        {
            hydrate_directory_entries(parent_dir, entries);
        }
    }

    fn record_file(&self, path: &Path, entry: PersistedFileIndex) {
        if let Some(parent) = path.parent() {
            self.persisted
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(parent.to_path_buf())
                .or_default()
                .push(entry);
        }
    }

    fn flush(&self) {}

    fn serves_unchanged(&self, _path: &Path, _bytes: &[u8]) -> bool {
        !self.redacts
    }
}

/// An over-cap file whose stream cannot be opened or read (gone, or not a
/// regular file) is unread, never a miss: whether it holds an anchor is
/// unknown.
#[test]
fn a_large_file_whose_stream_fails_is_unread() {
    let filter = AnchorFilter::new(&Prefilter::Single("needle".to_owned()))
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("a non-empty anchor builds a filter"));
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    for path in [dir.path().join("gone.rs"), dir.path().to_path_buf()] {
        assert!(
            matches!(
                filter.check_large(&path, u64::MAX),
                Anchored::Unread(SourceSkip::Unreadable(_))
            ),
            "{}",
            path.display()
        );
    }
}

#[test]
fn anchor_filter_hydrates_local_index_store_and_skips_cold_nonmatching_file_reads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("alpha.rs");
    let content = b"pub fn existing_function_name() -> usize { 1 }\n";
    std::fs::write(&file_path, content).expect("write");

    let settled = SourceStamp {
        size: content.len() as u64,
        modified_ns: 1_000,
        changed_ns: 1_000,
        inode: 77,
    };

    let store = Arc::new(FakeIndexStore::default());
    let store_dyn: Arc<dyn IndexPersistence> = Arc::clone(&store) as _;

    // First scan reads `alpha.rs` and records its trigrams + sha256 into `store`.
    let filter_one = AnchorFilter::with_index(
        &Prefilter::Single("unseen_anchor_token_xyz".to_owned()),
        Some(Arc::clone(&store_dyn)),
    )
    .expect("compile")
    .expect("filter");
    let first = filter_one.check(&file_path, Some(settled), 1024 * 1024);
    let Anchored::Miss(Some(digest_one)) = first else {
        panic!("expected Miss with sha256 digest");
    };

    // Simulate a cold CLI process: unlink the file on disk AND evict its trigram entry!
    // If `AnchorFilter::check` tried to open `file_path`, it would return `Unread`.
    // Hydrating from `store` proves absence with 0 file reads!
    std::fs::remove_file(&file_path).expect("unlink source");
    octocode_engine::search::trigram_index::evict_path(&file_path);

    let filter_two = AnchorFilter::with_index(
        &Prefilter::Single("unseen_anchor_token_xyz".to_owned()),
        Some(store_dyn),
    )
    .expect("compile")
    .expect("filter");
    let second = filter_two.check(&file_path, Some(settled), 1024 * 1024);
    let Anchored::Miss(Some(digest_two)) = second else {
        panic!("cold anchor check must hydrate from IndexPersistence with 0 file reads");
    };
    assert_eq!(digest_one, digest_two);
}

/// A file a read shows redacted is kept out of the store: a cold process
/// reads it again rather than trust a filter of text a reply never shows.
#[test]
fn anchor_filter_keeps_a_file_whose_read_redacts_it_out_of_the_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("settings.rs");
    let content = b"const KEY: &str = \"value\";\n";
    std::fs::write(&file_path, content).expect("write");
    let settled = SourceStamp {
        size: content.len() as u64,
        modified_ns: 2_000,
        changed_ns: 2_000,
        inode: 78,
    };
    let store = Arc::new(FakeIndexStore {
        redacts: true,
        ..FakeIndexStore::default()
    });
    let store_dyn: Arc<dyn IndexPersistence> = Arc::clone(&store) as _;
    let anchor = Prefilter::Single("unseen_anchor_token_xyz".to_owned());
    let filter = AnchorFilter::with_index(&anchor, Some(Arc::clone(&store_dyn)))
        .expect("compile")
        .expect("filter");
    assert!(matches!(
        filter.check(&file_path, Some(settled), 1024 * 1024),
        Anchored::Miss(Some(_))
    ));
    assert!(
        store
            .persisted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "nothing of the file reaches the store"
    );

    std::fs::remove_file(&file_path).expect("unlink source");
    octocode_engine::search::trigram_index::evict_path(&file_path);
    let cold = AnchorFilter::with_index(&anchor, Some(store_dyn))
        .expect("compile")
        .expect("filter");
    assert!(
        matches!(
            cold.check(&file_path, Some(settled), 1024 * 1024),
            Anchored::Unread(_)
        ),
        "a cold process reads the file again"
    );
}
