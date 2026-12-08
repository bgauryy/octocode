//! Per-canonical-path write mutexes and serialized disk edit/write helpers so concurrent
//! `MCP` / `ACP` sessions cannot interleave read-modify-write cycles on the same file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, bail};
use tiny_agent::window::{ABSENT_REVISION, Edit, check_revision, file_revision};

use super::changeset::ChangesetTracker;
use super::fs_access::read_disk;
use super::roots::ResolvedPath;

const MAX_PATH_LOCKS: usize = 512;

#[derive(Clone, Default)]
pub(crate) struct FileLocks {
    map: Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>,
}

impl FileLocks {
    pub(crate) fn lock_for(&self, canonical_or_full: &Path) -> Arc<Mutex<()>> {
        let key = canonical_or_full
            .canonicalize()
            .unwrap_or_else(|_| canonical_or_full.to_path_buf());
        let mut guard = self.map.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.len() >= MAX_PATH_LOCKS && !guard.contains_key(&key) {
            guard.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
    }
}

/// Writes `content` to `resolved` under its per-file lock, enforcing `expected_revision` and
/// recording Timeline + `ChangesetTracker` snapshots. Returns `(reply_text, newly_created)`.
pub(super) fn write_disk_locked(
    home: &Path,
    locks: &FileLocks,
    changesets: &ChangesetTracker,
    client: &str,
    resolved: &ResolvedPath,
    content: &str,
    expected_revision: Option<&str>,
) -> Result<(String, bool)> {
    let file_mutex = locks.lock_for(&resolved.full);
    let _guard = file_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let existed = resolved.full.symlink_metadata().is_ok();
    let existing = if existed {
        let text = read_disk(&resolved.full, &resolved.shown)?;
        let cur_rev = file_revision(text.as_bytes());
        check_revision(&cur_rev, expected_revision, &resolved.shown)?;
        crate::editor::timeline::record_local_save(home, &resolved.full, &text);
        Some(text)
    } else {
        if let Some(exp) = expected_revision.filter(|value| *value != ABSENT_REVISION) {
            bail!(
                "revision mismatch on `{}`: expected `{exp}`, but file does not exist yet",
                resolved.shown
            );
        }
        None
    };
    let warning = changesets.record_write(
        client,
        resolved,
        existing.as_deref(),
        expected_revision.is_some(),
    );
    crate::editor::fileops::save_content(
        &resolved.root,
        &resolved.root_rel,
        content.as_bytes(),
        expected_revision == Some(ABSENT_REVISION),
    )?;
    crate::editor::timeline::record_local_save(home, &resolved.full, content);
    let next_rev = file_revision(content.as_bytes());
    changesets.record_after(client, &resolved.full, &next_rev);
    let msg = match warning {
        Some(w) => format!("revision={next_rev}\n{w}"),
        None => format!("revision={next_rev}"),
    };
    Ok((msg, !existed))
}

/// Applies `edit` to `resolved` on disk under its per-file lock, enforcing `expected_revision`
/// and recording Timeline + `ChangesetTracker` snapshots.
pub(super) fn edit_disk_locked(
    home: &Path,
    locks: &FileLocks,
    changesets: &ChangesetTracker,
    client: &str,
    resolved: &ResolvedPath,
    edit: &Edit,
) -> Result<String> {
    let file_mutex = locks.lock_for(&resolved.full);
    let _guard = file_mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let current = read_disk(&resolved.full, &resolved.shown)?;
    let cur_rev = file_revision(current.as_bytes());
    check_revision(&cur_rev, edit.expected_revision.as_deref(), &resolved.shown)?;
    let next_text = edit.apply(&current)?;
    let warning = changesets.record_write(
        client,
        resolved,
        Some(&current),
        edit.expected_revision.is_some(),
    );
    crate::editor::timeline::record_local_save(home, &resolved.full, &current);
    crate::editor::fileops::write_file(&resolved.root, &resolved.root_rel, next_text.as_bytes())?;
    crate::editor::timeline::record_local_save(home, &resolved.full, &next_text);
    let next_rev = file_revision(next_text.as_bytes());
    changesets.record_after(client, &resolved.full, &next_rev);
    Ok(match warning {
        Some(w) => format!("revision={next_rev}\n{w}"),
        None => format!("revision={next_rev}"),
    })
}
