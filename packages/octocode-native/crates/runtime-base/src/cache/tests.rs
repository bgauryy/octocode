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

/// A layout bump retires the layout it replaces: for every live directory
/// named `<name>-v<N>` with `N > 1`, `<name>-v<N-1>` is retired (a release
/// wrote it, so the sweep must remove it), and no live directory is.
#[test]
fn every_superseded_layout_of_a_live_directory_is_retired() {
    let home = Path::new("/home");
    let retired: std::collections::BTreeSet<_> = Directory::retired(home).collect();
    let mut versioned = 0;
    for directory in Directory::ALL {
        let path = directory.path(home);
        assert!(!retired.contains(&path), "{} is live", path.display());
        let name = path.file_name().and_then(|name| name.to_str()).unwrap();
        let Some((stem, version)) = name.rsplit_once("-v") else {
            continue;
        };
        let Ok(version) = version.parse::<u32>() else {
            continue;
        };
        versioned += 1;
        if let Some(previous) = version.checked_sub(1).filter(|previous| *previous > 0) {
            let superseded = path.with_file_name(format!("{stem}-v{previous}"));
            assert!(
                retired.contains(&superseded),
                "{} replaced {} without retiring it",
                path.display(),
                superseded.display()
            );
        }
    }
    assert!(versioned > 0);
}

/// Store directories a store opens by path take their inventory entry's
/// tier and retention floor: a renamed layout keeps both.
#[test]
fn a_store_opened_on_an_inventory_directory_takes_its_defaults() {
    let home = Path::new("/home");
    for directory in Directory::ALL {
        let (tier, min_ttl) = Directory::defaults_for_path(&directory.path(home));
        match directory {
            Directory::SectionAssessments => assert_eq!(tier, TierPolicy::AuthoritativeDisk),
            _ => assert_eq!(tier, TierPolicy::StampValidated),
        }
        match directory {
            Directory::ProviderAnswers | Directory::LocalIndex => assert_eq!(min_ttl, None),
            _ => assert_eq!(min_ttl, directory.min_ttl()),
        }
    }
    assert_eq!(
        Directory::defaults_for_path(Path::new("/elsewhere/store")),
        (TierPolicy::StampValidated, None)
    );
}
