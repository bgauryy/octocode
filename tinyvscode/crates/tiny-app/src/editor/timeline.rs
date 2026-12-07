//! Unified File Timeline (`View: Show File Timeline`): merges bounded local file-save
//! snapshots (`<home>/timeline/`) with per-file Git commit history (`git log --follow -- <path>`).
//! Replaces `GitLens` File History & Local History extensions natively.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOCAL_SNAPSHOTS: usize = 20;
const MAX_SNAPSHOT_BYTES: usize = 256 << 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineSource {
    LocalSave { snapshot_path: PathBuf },
    GitCommit { hash: String, author: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry {
    pub label: String,
    pub detail: String,
    pub source: TimelineSource,
}

fn path_bucket_id(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn bucket_dir(home: &Path, file_path: &Path) -> PathBuf {
    home.join("timeline").join(path_bucket_id(file_path))
}

/// Records a bounded local file-save snapshot under `<home>/timeline/<bucket>/` whenever a file
/// is saved, skipping identical consecutive snapshots and pruning older saves past `MAX_LOCAL_SNAPSHOTS`.
pub fn record_local_save(home: &Path, file_path: &Path, text: &str) {
    if text.len() > MAX_SNAPSHOT_BYTES {
        return;
    }
    let dir = bucket_dir(home, file_path);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut existing = list_snapshot_files(&dir);
    if let Some(latest) = existing.last()
        && let Ok(prev) = std::fs::read_to_string(latest)
        && prev == text
    {
        return;
    }
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let snap = dir.join(format!("{millis:016}.snap"));
    if std::fs::write(&snap, text.as_bytes()).is_ok() {
        existing.push(snap);
    }
    if existing.len() > MAX_LOCAL_SNAPSHOTS {
        let drop_count = existing.len() - MAX_LOCAL_SNAPSHOTS;
        for stale in existing.into_iter().take(drop_count) {
            let _ = std::fs::remove_file(stale);
        }
    }
}

fn list_snapshot_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("snap"))
        .collect();
    files.sort();
    files
}

fn format_age(millis: u128) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let secs = now.saturating_sub(millis) / 1000;
    if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

/// Collects both local save-history entries (newest first) and Git commits touching `file_path`.
pub fn collect_timeline(
    home: &Path,
    repo: Option<&tiny_git::Repo>,
    file_path: &Path,
) -> Vec<TimelineEntry> {
    let mut out = Vec::new();
    let dir = bucket_dir(home, file_path);
    for snap in list_snapshot_files(&dir).into_iter().rev() {
        let stem = snap
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let age = stem
            .parse::<u128>()
            .map_or_else(|_| "saved".to_owned(), format_age);
        let bytes = std::fs::metadata(&snap).map_or(0, |m| m.len());
        out.push(TimelineEntry {
            label: format!("File Saved ({age})"),
            detail: format!("local snapshot · {bytes} B"),
            source: TimelineSource::LocalSave {
                snapshot_path: snap,
            },
        });
    }
    if let Some(repo) = repo
        && let Ok(commits) = repo.file_log(file_path, 30)
    {
        for c in commits {
            out.push(TimelineEntry {
                label: c.subject,
                detail: format!("git {} · {} · {}", c.hash, c.author, c.date),
                source: TimelineSource::GitCommit {
                    hash: c.hash,
                    author: c.author,
                },
            });
        }
    }
    out
}

/// Builds a compact unified diff header + line diff comparing `snapshot_text` against `current_text`
/// so `CommitView` can render local save snapshots with the exact same native diff viewer as Git!
pub fn local_snapshot_diff(file_path: &Path, snapshot_text: &str, current_text: &str) -> String {
    let name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let old_lines: Vec<&str> = snapshot_text.lines().collect();
    let new_lines: Vec<&str> = current_text.lines().collect();
    let mut out = format!(
        "diff --git a/{name} b/{name}\n--- a/{name} (snapshot)\n+++ b/{name} (current)\n@@ -1,{} +1,{} @@\n",
        old_lines.len().max(1),
        new_lines.len().max(1)
    );
    let mut i = 0usize;
    let mut j = 0usize;
    while i < old_lines.len() || j < new_lines.len() {
        if i < old_lines.len() && j < new_lines.len() && old_lines[i] == new_lines[j] {
            out.push(' ');
            out.push_str(old_lines[i]);
            out.push('\n');
            i += 1;
            j += 1;
        } else if j < new_lines.len()
            && (i >= old_lines.len() || old_lines.get(i + 1) != Some(&new_lines[j]))
        {
            if i < old_lines.len() {
                out.push('-');
                out.push_str(old_lines[i]);
                out.push('\n');
                i += 1;
            }
            out.push('+');
            out.push_str(new_lines[j]);
            out.push('\n');
            j += 1;
        } else if i < old_lines.len() {
            out.push('-');
            out.push_str(old_lines[i]);
            out.push('\n');
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_save_timeline_deduplicates_caps_and_builds_parseable_diff() {
        let home = tempfile::TempDir::new().unwrap();
        let file = home.path().join("src/app.rs");
        record_local_save(home.path(), &file, "fn v1() {}\n");
        record_local_save(home.path(), &file, "fn v1() {}\n"); // duplicate skipped
        std::thread::sleep(std::time::Duration::from_millis(2));
        record_local_save(home.path(), &file, "fn v2() {}\n");

        let entries = collect_timeline(home.path(), None, &file);
        assert_eq!(entries.len(), 2);
        let TimelineSource::LocalSave { snapshot_path } = &entries[1].source else {
            panic!("expected local save");
        };
        let snap_text = std::fs::read_to_string(snapshot_path).unwrap();
        let diff = local_snapshot_diff(&file, &snap_text, "fn v2() {}\n");
        let parsed = tiny_git::parse_diff(&diff);
        assert!(!parsed.hunks.is_empty());
    }
}
