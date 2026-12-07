//! `RECENT` history (`MAX_RECENT_ENTRIES` MRU + pinned entries) and workspace-spec `SESSION` helpers.

use anyhow::Result;
use redb::{ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use super::{SESSION, Session, Store, failed, now};
use crate::WorkspaceSpec;

pub(super) const RECENT: TableDefinition<&str, &[u8]> = TableDefinition::new("recent");

/// Maximum unpinned + pinned rows retained in the `RECENT` table.
pub const MAX_RECENT_ENTRIES: usize = 100;

/// Kind badge shown in Welcome and `File: Open Recent…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecentKind {
    Folder,
    WorkspaceFile,
    MultiRoot,
}

/// One persisted recent folder or workspace row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub key: String,
    pub spec: WorkspaceSpec,
    pub label: String,
    pub subtitle: String,
    pub kind: RecentKind,
    pub pinned: bool,
    pub last_opened: u64,
    pub folder_count: usize,
}

fn kind_of(spec: &WorkspaceSpec) -> RecentKind {
    match spec {
        WorkspaceSpec::NoWorkspace | WorkspaceSpec::SingleFolder(_) => RecentKind::Folder,
        WorkspaceSpec::MultiRoot { file: Some(_), .. } => RecentKind::WorkspaceFile,
        WorkspaceSpec::MultiRoot { file: None, .. } => RecentKind::MultiRoot,
    }
}

fn sort_recent(entries: &mut [RecentEntry]) {
    entries.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.last_opened.cmp(&a.last_opened))
            .then_with(|| a.label.cmp(&b.label))
    });
}

impl Store {
    /// Records `spec` in `RECENT`, preserving any existing `pinned` flag and pruning excess unpinned rows.
    pub fn record_recent(&self, spec: &WorkspaceSpec) -> Result<()> {
        if spec.is_empty() {
            return Ok(());
        }
        let entry_key = spec.storage_key();
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(RECENT).map_err(failed)?;
            let mut all = Vec::new();
            let mut max_ts = now();
            let mut was_pinned = false;
            for item in table.iter().map_err(failed)? {
                let (k, v) = item.map_err(failed)?;
                if let Ok(parsed) = serde_json::from_slice::<RecentEntry>(v.value()) {
                    max_ts = max_ts.max(parsed.last_opened.saturating_add(1));
                    if k.value() == entry_key {
                        was_pinned = parsed.pinned;
                    } else {
                        all.push(parsed);
                    }
                }
            }
            let updated = RecentEntry {
                key: entry_key.clone(),
                spec: spec.clone(),
                label: spec.display_name(),
                subtitle: spec.subtitle(),
                kind: kind_of(spec),
                pinned: was_pinned,
                last_opened: max_ts,
                folder_count: spec.roots().len(),
            };
            let encoded = serde_json::to_vec(&updated).map_err(failed)?;
            table
                .insert(entry_key.as_str(), encoded.as_slice())
                .map_err(failed)?;

            all.push(updated);
            if all.len() > MAX_RECENT_ENTRIES {
                sort_recent(&mut all);
                let mut kept = 0usize;
                for candidate in all {
                    if candidate.pinned || kept < MAX_RECENT_ENTRIES {
                        kept += 1;
                    } else {
                        table.remove(candidate.key.as_str()).map_err(failed)?;
                    }
                }
            }
        }
        write.commit().map_err(failed)
    }

    /// Lists all `RECENT` entries ordered `(pinned DESC, last_opened DESC, label ASC)`.
    pub fn recent_entries(&self) -> Result<Vec<RecentEntry>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(RECENT).map_err(failed)?;
        let mut out = Vec::new();
        for item in table.iter().map_err(failed)? {
            let (_k, v) = item.map_err(failed)?;
            if let Ok(entry) = serde_json::from_slice::<RecentEntry>(v.value()) {
                out.push(entry);
            }
        }
        sort_recent(&mut out);
        Ok(out)
    }

    /// Pins or unpins a `RECENT` entry by `key`. Returns `true` if found.
    pub fn set_recent_pinned(&self, entry_key: &str, pinned: bool) -> Result<bool> {
        let write = self.db.begin_write().map_err(failed)?;
        let updated = {
            let mut table = write.open_table(RECENT).map_err(failed)?;
            let current = table
                .get(entry_key)
                .map_err(failed)?
                .and_then(|v| serde_json::from_slice::<RecentEntry>(v.value()).ok());
            if let Some(mut entry) = current {
                entry.pinned = pinned;
                let bytes = serde_json::to_vec(&entry).map_err(failed)?;
                table.insert(entry_key, bytes.as_slice()).map_err(failed)?;
                true
            } else {
                false
            }
        };
        write.commit().map_err(failed)?;
        Ok(updated)
    }

    /// Removes one `RECENT` entry by `key`.
    pub fn remove_recent(&self, entry_key: &str) -> Result<bool> {
        let write = self.db.begin_write().map_err(failed)?;
        let existed = write
            .open_table(RECENT)
            .map_err(failed)?
            .remove(entry_key)
            .map_err(failed)?
            .is_some();
        write.commit().map_err(failed)?;
        Ok(existed)
    }

    /// Clears all unpinned `RECENT` entries, keeping pinned workspaces intact.
    pub fn clear_unpinned_recent(&self) -> Result<usize> {
        let write = self.db.begin_write().map_err(failed)?;
        let mut removed = 0usize;
        {
            let mut table = write.open_table(RECENT).map_err(failed)?;
            let mut drop_keys = Vec::new();
            for item in table.iter().map_err(failed)? {
                let (k, v) = item.map_err(failed)?;
                let pinned = serde_json::from_slice::<RecentEntry>(v.value())
                    .is_ok_and(|entry| entry.pinned);
                if !pinned {
                    drop_keys.push(k.value().to_owned());
                }
            }
            for k in drop_keys {
                if table.remove(k.as_str()).map_err(failed)?.is_some() {
                    removed += 1;
                }
            }
        }
        write.commit().map_err(failed)?;
        Ok(removed)
    }

    /// Reads the saved `Session` for any `WorkspaceSpec` (`SingleFolder` shares keys with `Store::session`).
    pub fn workspace_session(&self, spec: &WorkspaceSpec) -> Result<Option<Session>> {
        if spec.is_empty() {
            return Ok(None);
        }
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(SESSION).map_err(failed)?;
        let k = spec.storage_key();
        let found = table.get(k.as_str()).map_err(failed)?;
        Ok(found.and_then(|value| serde_json::from_slice(value.value()).ok()))
    }

    /// Saves the `Session` for any `WorkspaceSpec` (`NoWorkspace` is ignored).
    pub fn save_workspace_session(&self, spec: &WorkspaceSpec, session: &Session) -> Result<()> {
        if spec.is_empty() {
            return Ok(());
        }
        let json = serde_json::to_vec(session).map_err(failed)?;
        let write = self.db.begin_write().map_err(failed)?;
        let k = spec.storage_key();
        write
            .open_table(SESSION)
            .map_err(failed)?
            .insert(k.as_str(), json.as_slice())
            .map_err(failed)?;
        write.commit().map_err(failed)
    }
}
