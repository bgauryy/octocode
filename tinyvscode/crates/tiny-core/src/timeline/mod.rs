//! Unified File Timeline (`View: Show File Timeline`): merges bounded local file-save
//! snapshots (`<home>/timeline/`) with per-file Git commit history (`git log --follow -- <path>`).
//! Enforces `0700`/`0600` POSIX confinement, secret-file filtering, off-thread snapshot writes,
//! and exact Myers shortest-edit-script line diffs.

mod diff;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{SystemTime, UNIX_EPOCH};

pub use diff::local_snapshot_diff;

const MAX_LOCAL_SNAPSHOTS: usize = 20;
pub const MAX_SNAPSHOT_BYTES: usize = 256 << 10;
const ASYNC_QUEUE_CAPACITY: usize = 64;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
static TIMELINE_WRITER: OnceLock<SyncSender<(PathBuf, PathBuf, String)>> = OnceLock::new();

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
    format!(
        "{:016x}",
        tiny_config::ipc::socket::fnv1a64(path.to_string_lossy().as_bytes())
    )
}

fn bucket_dir(home: &Path, file_path: &Path) -> PathBuf {
    home.join("timeline").join(path_bucket_id(file_path))
}

/// Returns `true` when `file_path` names an environment, private-key, token, or credential file
/// whose plaintext snapshots must never be persisted under `<home>/timeline/`.
pub fn is_secret_timeline_path(file_path: &Path) -> bool {
    let Some(raw_name) = file_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name = raw_name.to_ascii_lowercase();
    if name == ".env" {
        return true;
    }
    if let Some(suffix) = name.strip_prefix(".env.") {
        return !matches!(suffix, "example" | "sample" | "template" | "dist");
    }
    if matches!(
        name.as_str(),
        ".npmrc"
            | ".netrc"
            | ".pypirc"
            | ".dockerconfigjson"
            | "credentials"
            | "credentials.json"
            | "secrets.json"
            | "secrets.yaml"
            | "secrets.yml"
            | "secrets.toml"
            | "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
    ) || name.starts_with("client_secret")
        || name.starts_with("id_rsa.")
        || name.starts_with("id_ed25519.")
    {
        return true;
    }
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        ext.as_deref(),
        Some("pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "kdbx" | "asc")
    )
}

fn create_private_dir_all(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        if let Some(parent) = dir.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

fn write_private_file_atomic(dir: &Path, target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".snap.tmp.{}.{seq}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(bytes)?;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        #[cfg(not(unix))]
        {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)?;
            file.write_all(bytes)?;
        }
        std::fs::rename(&tmp, target)
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res
}

fn snapshot_seq(path: &Path) -> Option<u128> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.parse::<u128>().ok())
}

/// Records a bounded local file-save snapshot under `<home>/timeline/<bucket>/` (`0700`/`0600`),
/// skipping secret files, identical consecutive snapshots, and pruning past `MAX_LOCAL_SNAPSHOTS`.
pub fn record_local_save(home: &Path, file_path: &Path, text: &str) {
    if text.len() > MAX_SNAPSHOT_BYTES || is_secret_timeline_path(file_path) {
        return;
    }
    let dir = bucket_dir(home, file_path);
    if create_private_dir_all(&dir).is_err() {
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
    let next_seq = existing
        .last()
        .and_then(|p| snapshot_seq(p))
        .map_or(millis, |prev| millis.max(prev.saturating_add(1)));
    let snap = dir.join(format!("{next_seq:016}.snap"));
    if write_private_file_atomic(&dir, &snap, text.as_bytes()).is_ok() {
        existing.push(snap);
    }
    if existing.len() > MAX_LOCAL_SNAPSHOTS {
        let drop_count = existing.len() - MAX_LOCAL_SNAPSHOTS;
        for stale in existing.into_iter().take(drop_count) {
            let _ = std::fs::remove_file(stale);
        }
    }
}

/// Enqueues `record_local_save` onto a single bounded FIFO background worker so autosave, manual
/// save, and open-tab agent writes never block frames, race out-of-order, or spawn thread storms.
pub fn record_local_save_async(home: PathBuf, file_path: PathBuf, text: String) {
    if text.len() > MAX_SNAPSHOT_BYTES || is_secret_timeline_path(&file_path) {
        return;
    }
    let tx = TIMELINE_WRITER.get_or_init(|| {
        let (tx, rx) = sync_channel::<(PathBuf, PathBuf, String)>(ASYNC_QUEUE_CAPACITY);
        let _ = std::thread::Builder::new()
            .name("timeline-writer".into())
            .spawn(move || {
                while let Ok((h, p, t)) = rx.recv() {
                    record_local_save(&h, &p, &t);
                }
            });
        tx
    });
    let _ = tx.try_send((home, file_path, text));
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
    crate::codec::age_label(secs)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_save_timeline_deduplicates_caps_and_builds_parseable_diff() {
        let home = tempfile::TempDir::new().unwrap();
        for secret in [
            ".env",
            ".env.local",
            "server.key",
            "cert.pem",
            "credentials.json",
        ] {
            let p = home.path().join(secret);
            record_local_save(home.path(), &p, "API_KEY=top_secret\n");
            assert!(
                collect_timeline(home.path(), None, &p).is_empty(),
                "{secret}"
            );
        }
        record_local_save(
            home.path(),
            &home.path().join(".env.example"),
            "PORT=3000\n",
        );
        assert_eq!(
            collect_timeline(home.path(), None, &home.path().join(".env.example")).len(),
            1
        );

        let file = home.path().join("src/app.rs");
        record_local_save(home.path(), &file, "fn a() {}\nfn b() {}\nfn c() {}\n");
        record_local_save(home.path(), &file, "fn a() {}\nfn b() {}\nfn c() {}\n");
        // No sleep: sub-millisecond back-to-back saves must advance monotonic seq without overwriting!
        let updated = "fn a() {}\nlet x = 1;\nlet y = 2;\nlet z = 3;\nfn b() {}\nfn c() {}\n";
        record_local_save(home.path(), &file, updated);

        let entries = collect_timeline(home.path(), None, &file);
        assert_eq!(entries.len(), 2);
        let TimelineSource::LocalSave { snapshot_path } = &entries[1].source else {
            panic!("expected local save");
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let f_mode = std::fs::metadata(snapshot_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            let d_mode = std::fs::metadata(snapshot_path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(f_mode, 0o600);
            assert_eq!(d_mode, 0o700);
        }
        let snap_text = std::fs::read_to_string(snapshot_path).unwrap();
        let diff = local_snapshot_diff(&file, &snap_text, updated);
        let parsed = tiny_git::parse_diff(&diff);
        assert!(!parsed.hunks.is_empty());
        let added = diff
            .lines()
            .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
            .count();
        let deleted = diff
            .lines()
            .filter(|l| l.starts_with('-') && !l.starts_with("---"))
            .count();
        assert_eq!((added, deleted), (3, 0));
    }
}
