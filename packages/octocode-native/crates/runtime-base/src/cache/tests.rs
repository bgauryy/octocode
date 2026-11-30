use super::*;
use crate::cache::disk::DiskHeader;
use crate::cache::disk::ENTRY_EXTENSION;
use std::path::Path;
mod capacity;
mod disk;
mod entry_locks;
mod memory;
mod rows;

fn key(resource: &str, credential: &str) -> CacheKey {
    CacheKey {
        namespace: "test".into(),
        scope: format!("https://api.github.com#{credential}"),
        resource: resource.into(),
    }
}

fn volatile(seconds: u64) -> CacheClass {
    CacheClass::Volatile {
        ttl: Duration::from_secs(seconds),
    }
}

/// The entry files directly under `dir`.
pub(crate) fn entry_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == ENTRY_EXTENSION))
        .collect()
}

/// Rewind every entry under `dir` by `seconds`: its header's store time.
pub(crate) fn age_disk_entries(dir: &Path, seconds: u64) {
    for file in entry_files(dir) {
        let bytes = fs::read(&file).unwrap();
        let (header, value) = DiskHeader::split(&bytes).unwrap();
        let header = DiskHeader {
            stored_at_unix: header.stored_at_unix - seconds,
            ..header
        };
        let mut rewritten = serde_json::to_vec(&header).unwrap();
        rewritten.push(b'\n');
        rewritten.extend_from_slice(value);
        fs::write(&file, rewritten).unwrap();
    }
}

/// Saved language-server symbol answers outlive the session that read them:
/// their store is in the inventory maintenance prunes and `cache clear`
/// removes, under the home but not under `tmp`, and shares its directory
/// with no other store, live or retired.
#[test]
fn saved_lsp_symbols_are_a_lasting_store_of_the_inventory() {
    let home = Path::new("/home");
    let symbols = Directory::LspSymbols.path(home);
    assert!(
        Directory::ALL
            .iter()
            .any(|directory| directory.path(home) == symbols)
    );
    assert!(symbols.starts_with(home) && !symbols.starts_with(home.join("tmp")));
    let distinct: std::collections::BTreeSet<_> = Directory::ALL
        .iter()
        .map(|directory| directory.path(home))
        .collect();
    assert_eq!(distinct.len(), Directory::ALL.len());
    assert!(Directory::retired(home).all(|retired| retired != symbols));
}
