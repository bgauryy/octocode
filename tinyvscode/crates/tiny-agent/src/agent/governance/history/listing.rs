//! Disposable projection cache. Journals and their filesystem identities remain authoritative.
use super::History;
use anyhow::{Result, ensure};
use serde_json::Value;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

const CACHE_ENTRIES: usize = 256;
const MAX_PROJECTION_BYTES: usize = 4096;
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}
struct Entry {
    stamp: Stamp,
    projection: Value,
}
static CACHE: OnceLock<Mutex<VecDeque<Entry>>> = OnceLock::new();
fn cache() -> &'static Mutex<VecDeque<Entry>> {
    CACHE.get_or_init(Mutex::default)
}
impl History {
    fn listing_stamp(&self, id: &str) -> Result<Stamp> {
        let hot = self.path(id)?;
        let (path, meta) = match fs::symlink_metadata(&hot) {
            Ok(meta) => (hot, meta),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let cold = hot.with_extension("json.gz");
                match fs::symlink_metadata(&cold) {
                    Ok(meta) => (cold, meta),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        let meta = fs::symlink_metadata(&hot)?;
                        (hot, meta)
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            Err(err) => return Err(err.into()),
        };
        ensure!(meta.is_file(), "Expected a regular chat file");
        Ok(Stamp {
            path,
            modified: meta.modified()?,
            len: meta.len(),
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }
    pub(super) fn cached_listing(&self, id: &str) -> Result<(Value, SystemTime)> {
        let (mut value, modified, _) = self.listing_projection(id)?;
        if let Some(progress) = self.recovery_plan(id, &value)? {
            value["planProgress"] = serde_json::json!(progress);
        }
        Ok((value, modified))
    }
    fn listing_projection(&self, id: &str) -> Result<(Value, SystemTime, bool)> {
        let stamp = self.listing_stamp(id)?;
        // Unix change time + inode detect replacements even with preserved mtime and size.
        // Other platforms keep the authoritative read until equivalent identity is available.
        if cfg!(unix) {
            let mut entries = cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = entries.iter().position(|entry| entry.stamp == stamp) {
                let entry = entries.remove(index).expect("located cache entry");
                let result = (entry.projection.clone(), stamp.modified, true);
                entries.push_back(entry);
                return Ok(result);
            }
        }
        let (reader, modified) = self.reader(id)?;
        let projection = self.listing_from(id, reader)?;
        if cfg!(unix)
            && self.listing_stamp(id).ok().as_ref() == Some(&stamp)
            && projection.to_string().len() <= MAX_PROJECTION_BYTES
        {
            let mut entries = cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.retain(|entry| entry.stamp.path != stamp.path);
            while entries.len() >= CACHE_ENTRIES {
                entries.pop_front();
            }
            entries.push_back(Entry {
                stamp,
                projection: projection.clone(),
            });
        }
        Ok((projection, modified, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_cache_observes_replacement_removal_and_symlinks() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-opt/history");
        fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let history = History(dir.path().into(), None);
        let path = history.path("direct-test").unwrap();
        fs::write(
            &path,
            r#"{"listing":{"cwd":"ws","title":"old"},"messages":[]}"#,
        )
        .unwrap();
        assert_eq!(
            history.cached_listing("direct-test").unwrap().0["title"],
            "old"
        );
        assert_eq!(
            history.cached_listing("direct-test").unwrap().0["title"],
            "old"
        );
        assert_eq!(
            history.listing_projection("direct-test").unwrap().2,
            cfg!(unix)
        );
        let replacement = path.with_extension("new");
        fs::write(
            &replacement,
            r#"{"listing":{"cwd":"ws","title":"new"},"messages":[]}"#,
        )
        .unwrap();
        fs::rename(replacement, &path).unwrap();
        assert_eq!(
            history.cached_listing("direct-test").unwrap().0["title"],
            "new"
        );
        fs::remove_file(&path).unwrap();
        assert!(history.cached_listing("direct-test").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("missing", &path).unwrap();
            assert!(history.cached_listing("direct-test").is_err());
        }
    }
}
