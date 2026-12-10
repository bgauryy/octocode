//! Toolchain detections (`rustup which rust-analyzer`, `xcrun --find clangd`) remembered on
//! disk, so a later launch resolves the server with two `stat`s instead of a subprocess.
//!
//! An entry holds the tool's path and modification time and the answer's path. It is reused
//! only while the tool is unchanged (an update or a toolchain switch rewrites it) and the
//! answer is still an executable file; otherwise the detection runs again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::process::is_executable;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    tool: PathBuf,
    tool_modified: u128,
    found: PathBuf,
}

/// Serializes writers in this process; the file itself is replaced atomically.
static WRITING: Mutex<()> = Mutex::new(());

fn file(dir: &Path) -> PathBuf {
    dir.join("toolchain.json")
}

fn modified(path: &Path) -> Option<u128> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_nanos())
}

fn load(dir: &Path) -> BTreeMap<String, Entry> {
    std::fs::read_to_string(file(dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The remembered answer of `detection` run through `tool`, when both are unchanged.
pub(crate) fn recall(dir: &Path, detection: &str, tool: &Path) -> Option<PathBuf> {
    let entry = load(dir).remove(detection)?;
    (entry.tool == tool
        && modified(tool) == Some(entry.tool_modified)
        && is_executable(&entry.found))
    .then_some(entry.found)
}

/// Remembers that `detection` run through `tool` answered `found`.
pub(crate) fn remember(dir: &Path, detection: &str, tool: &Path, found: &Path) {
    let Some(tool_modified) = modified(tool) else {
        return;
    };
    let _guard = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = load(dir);
    all.insert(
        detection.to_owned(),
        Entry {
            tool: tool.to_path_buf(),
            tool_modified,
            found: found.to_path_buf(),
        },
    );
    let Ok(body) = serde_json::to_string_pretty(&all) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let staged = dir.join(format!("toolchain.{}.tmp", std::process::id()));
    if std::fs::write(&staged, body).is_ok() {
        let _ = std::fs::rename(&staged, file(dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn executable(path: &Path) {
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn an_answer_is_recalled_until_the_tool_or_the_answer_changes() {
        let temp = tempfile::TempDir::new().unwrap();
        let (dir, tool, found) = (
            temp.path().join("discovery"),
            temp.path().join("rustup"),
            temp.path().join("rust-analyzer"),
        );
        executable(&tool);
        executable(&found);
        assert_eq!(recall(&dir, "rustup which rust-analyzer", &tool), None);
        remember(&dir, "rustup which rust-analyzer", &tool, &found);
        assert_eq!(
            recall(&dir, "rustup which rust-analyzer", &tool),
            Some(found.clone())
        );
        assert_eq!(recall(&dir, "xcrun --find clangd", &tool), None);

        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&tool)
            .and_then(|f| f.set_modified(later))
            .unwrap();
        assert_eq!(
            recall(&dir, "rustup which rust-analyzer", &tool),
            None,
            "the tool was updated"
        );

        remember(&dir, "rustup which rust-analyzer", &tool, &found);
        std::fs::remove_file(&found).unwrap();
        assert_eq!(
            recall(&dir, "rustup which rust-analyzer", &tool),
            None,
            "the answer is gone"
        );
    }
}
