//! A process-wide index of search-folder listings, so resolving every catalog server costs one
//! `read_dir` per folder instead of one `stat` per (program × folder × suffix).
//!
//! A listing is reused only while the folder's modification time is unchanged: adding or
//! removing an entry changes it on APFS, ext4 and NTFS. A folder modified within [`SETTLING`] is
//! read but not kept, so a second-granularity filesystem cannot hide a program installed in the
//! same second the folder was listed. The index stores names only; the caller still checks
//! that the candidate is an executable file.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

/// How recently modified a folder may be and still have its listing kept.
const SETTLING: Duration = Duration::from_secs(2);

struct Listing {
    modified: SystemTime,
    names: HashSet<OsString>,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, Listing>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Listing>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Names compare case-insensitively where the filesystem usually does (Windows).
fn key(name: &OsString) -> OsString {
    if cfg!(windows) {
        name.to_string_lossy().to_lowercase().into()
    } else {
        name.clone()
    }
}

/// Whether `dir` lists `name`; `false` for a missing or unreadable folder.
pub(super) fn lists(dir: &Path, name: &str) -> bool {
    let Ok(meta) = std::fs::metadata(dir) else {
        return false;
    };
    if !meta.is_dir() {
        return false;
    }
    let wanted = key(&OsString::from(name));
    let modified = meta.modified().ok();
    if let Some(modified) = modified {
        let held = cache().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(listing) = held.get(dir).filter(|l| l.modified == modified) {
            return listing.names.contains(&wanted);
        }
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let names: HashSet<OsString> = entries.flatten().map(|e| key(&e.file_name())).collect();
    let found = names.contains(&wanted);
    let settled = modified.filter(|m| {
        SystemTime::now()
            .duration_since(*m)
            .is_ok_and(|age| age >= SETTLING)
    });
    if let Some(modified) = settled {
        cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(dir.to_path_buf(), Listing { modified, names });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn age(dir: &Path, seconds: u64) {
        let past = SystemTime::now() - Duration::from_secs(seconds);
        std::fs::File::open(dir)
            .and_then(|f| f.set_modified(past))
            .unwrap();
    }

    #[test]
    fn a_settled_listing_is_reused_until_the_folder_changes() {
        let temp = tempfile::TempDir::new().unwrap();
        let dir = temp.path();
        std::fs::write(dir.join("tool"), "").unwrap();
        age(dir, 60);
        assert!(lists(dir, "tool"));
        assert!(!lists(dir, "other"));
        assert!(cache().lock().unwrap().contains_key(dir), "settled: kept");
        std::fs::write(dir.join("other"), "").unwrap();
        // Adding an entry moved the folder's modification time: the listing is read again.
        assert!(lists(dir, "other"));
    }

    #[test]
    fn a_just_modified_folder_is_read_every_time() {
        let temp = tempfile::TempDir::new().unwrap();
        let dir = temp.path();
        std::fs::write(dir.join("tool"), "").unwrap();
        assert!(lists(dir, "tool"));
        assert!(
            !cache().lock().unwrap().contains_key(dir),
            "settling: not kept"
        );
    }

    #[test]
    fn missing_folders_and_files_list_nothing() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join("plain");
        std::fs::write(&file, "").unwrap();
        assert!(!lists(&temp.path().join("absent"), "x"));
        assert!(!lists(&file, "x"));
    }
}
