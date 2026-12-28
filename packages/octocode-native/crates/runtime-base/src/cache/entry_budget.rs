//! A byte budget over a directory of entries (each direct child, a file or a
//! directory, one entry), held when an entry is written: a store that is not
//! a [`super::Store`] (the URL captures a read lead names by path) evicts its
//! oldest entries then, not only at the daily sweep.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Evict the entries of `root`, least recently written first, until their
/// bytes are within `max_bytes`; `keep` (the entry just written) is never
/// evicted. Returns the bytes left. An entry is aged by its own modification
/// time (a directory's changes when a file in it is written or replaced).
pub fn cap_entries(root: &Path, max_bytes: u64, keep: Option<&Path>) -> u64 {
    let Ok(children) = std::fs::read_dir(root) else {
        return 0;
    };
    let mut entries = children
        .flatten()
        .filter_map(|child| {
            let path = child.path();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            let bytes = if meta.is_dir() {
                tree_bytes(&path)
            } else {
                meta.len()
            };
            let written = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((written, bytes, path, meta.is_dir()))
        })
        .collect::<Vec<_>>();
    let mut total = entries
        .iter()
        .map(|(_, bytes, _, _)| *bytes)
        .fold(0u64, u64::saturating_add);
    if total <= max_bytes {
        return total;
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    for (_, bytes, path, dir) in entries {
        if total <= max_bytes {
            break;
        }
        if keep == Some(path.as_path()) {
            continue;
        }
        let removed = if dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        // Gone either way: removed here, or by another writer's eviction.
        if removed.is_ok() || std::fs::symlink_metadata(&path).is_err() {
            total = total.saturating_sub(bytes);
        }
    }
    total
}

/// Bytes of the regular files under `dir`, symlinks not followed.
fn tree_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(child.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(child.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[cfg(test)]
mod tests;
