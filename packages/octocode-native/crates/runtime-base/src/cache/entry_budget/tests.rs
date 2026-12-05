use super::cap_entries;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// An entry directory of `bytes` bytes under `root`, last written `ago`.
fn entry(root: &Path, name: &str, bytes: usize, ago: Duration) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("entry dir");
    let file = dir.join("source.txt");
    std::fs::write(&file, vec![b'x'; bytes]).expect("entry file");
    let when = SystemTime::now() - ago;
    for path in [&file, &dir] {
        std::fs::File::open(path)
            .expect("open")
            .set_modified(when)
            .expect("mtime");
    }
    dir
}

/// Bytes of the regular files under `root`.
fn bytes_under(root: &Path) -> u64 {
    walkdir(root).map_or(0, |files| files.iter().map(|(_, len)| len).sum())
}

fn walkdir(root: &Path) -> Option<Vec<(PathBuf, u64)>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let meta = entry.metadata().ok()?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files.push((entry.path(), meta.len()));
            }
        }
    }
    Some(files)
}

/// A write past the budget evicts the oldest entries until the directory is
/// within it, by bytes; the entry just written stays.
#[test]
fn entries_past_the_budget_are_evicted_oldest_first_by_bytes() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("capture");
    let size = 1_000;
    let entries = (0..5)
        .map(|age| {
            entry(
                &root,
                &format!("e{age}"),
                size,
                Duration::from_secs(60 * (5 - age)),
            )
        })
        .collect::<Vec<_>>();
    let newest = entries.last().expect("entries");
    let budget = 2 * size as u64 + size as u64 / 2;
    let kept = cap_entries(&root, budget, Some(newest));
    assert!(kept <= budget, "{kept} > {budget}");
    assert_eq!(kept, bytes_under(&root));
    assert!(newest.exists(), "the entry just written stays");
    assert!(!entries[0].exists(), "the oldest goes first");
    assert_eq!(
        entries.iter().filter(|entry| entry.exists()).count(),
        2,
        "two entries fit the budget"
    );
}

/// A directory within its budget loses nothing, and the entry just written
/// stays even when it alone is larger than the budget.
#[test]
fn a_directory_within_budget_keeps_everything_and_the_kept_entry_stays() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("capture");
    let old = entry(&root, "old", 100, Duration::from_secs(600));
    let big = entry(&root, "big", 4_000, Duration::ZERO);
    assert_eq!(cap_entries(&root, 10_000, Some(&big)), 4_100);
    assert!(old.exists() && big.exists());
    assert_eq!(cap_entries(&root, 1_000, Some(&big)), 4_000);
    assert!(!old.exists() && big.exists());
    assert_eq!(cap_entries(&dir.path().join("missing"), 1, None), 0);
}
