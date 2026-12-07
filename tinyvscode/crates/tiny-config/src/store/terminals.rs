use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use redb::{ReadableDatabase, ReadableTable};

use super::{
    FolderTerminals, MAX_TERMINAL_SNAPSHOTS, SNAP_HEADER_BYTES, Store, TERM_META_PREFIX,
    TERM_SNAP_PREFIX, TERMINAL_SNAPSHOT_BYTES, TERMINAL_STATE, failed, key,
};

impl Store {
    pub fn folder_terminals(&self, folder: &Path) -> Result<Option<FolderTerminals>> {
        let full = format!("{TERM_META_PREFIX}{}", key(folder));
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(TERMINAL_STATE).map_err(failed)?;
        let found = table.get(full.as_str()).map_err(failed)?;
        Ok(found.and_then(|value| serde_json::from_slice(value.value()).ok()))
    }

    pub fn save_folder_terminals(&self, folder: &Path, state: &FolderTerminals) -> Result<()> {
        let full = format!("{TERM_META_PREFIX}{}", key(folder));
        let json = serde_json::to_vec(state).map_err(failed)?;
        let write = self.db.begin_write().map_err(failed)?;
        write
            .open_table(TERMINAL_STATE)
            .map_err(failed)?
            .insert(full.as_str(), json.as_slice())
            .map_err(failed)?;
        write.commit().map_err(failed)
    }

    pub fn terminal_snapshot(&self, id: u64) -> Result<Option<Vec<u8>>> {
        let full = format!("{TERM_SNAP_PREFIX}{id}");
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(TERMINAL_STATE).map_err(failed)?;
        let Some(found) = table.get(full.as_str()).map_err(failed)? else {
            return Ok(None);
        };
        let raw = found.value();
        if raw.len() < SNAP_HEADER_BYTES {
            return Ok(None);
        }
        Ok(Some(raw[SNAP_HEADER_BYTES..].to_vec()))
    }

    pub fn save_terminal_snapshot(&self, id: u64, bytes: &[u8]) -> Result<()> {
        if bytes.len() > TERMINAL_SNAPSHOT_BYTES {
            bail!(
                "terminal snapshot ({} bytes) exceeds cap ({TERMINAL_SNAPSHOT_BYTES} bytes)",
                bytes.len()
            );
        }
        let full = format!("{TERM_SNAP_PREFIX}{id}");
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(TERMINAL_STATE).map_err(failed)?;
            let mut entries: Vec<(u64, String)> = Vec::new();
            let mut max_seq = 0u64;
            for entry in table.range(TERM_SNAP_PREFIX..).map_err(failed)? {
                let (other, stored) = entry.map_err(failed)?;
                let name = other.value();
                if !name.starts_with(TERM_SNAP_PREFIX) {
                    break;
                }
                let seq = stored
                    .value()
                    .get(..SNAP_HEADER_BYTES)
                    .and_then(|hdr| <[u8; SNAP_HEADER_BYTES]>::try_from(hdr).ok())
                    .map_or(0, u64::from_be_bytes);
                max_seq = max_seq.max(seq);
                if name != full {
                    entries.push((seq, name.to_owned()));
                }
            }
            let now_ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
            let seq = now_ns.max(max_seq.saturating_add(1));
            let mut record = Vec::with_capacity(SNAP_HEADER_BYTES + bytes.len());
            record.extend_from_slice(&seq.to_be_bytes());
            record.extend_from_slice(bytes);
            table
                .insert(full.as_str(), record.as_slice())
                .map_err(failed)?;

            if entries.len() >= MAX_TERMINAL_SNAPSHOTS {
                entries.sort_unstable_by_key(|a| a.0);
                let excess = entries.len() + 1 - MAX_TERMINAL_SNAPSHOTS;
                for (_, stale_key) in entries.into_iter().take(excess) {
                    table.remove(stale_key.as_str()).map_err(failed)?;
                }
            }
        }
        write.commit().map_err(failed)
    }

    pub fn remove_terminal_snapshot(&self, id: u64) -> Result<()> {
        let full = format!("{TERM_SNAP_PREFIX}{id}");
        let write = self.db.begin_write().map_err(failed)?;
        write
            .open_table(TERMINAL_STATE)
            .map_err(failed)?
            .remove(full.as_str())
            .map_err(failed)?;
        write.commit().map_err(failed)
    }

    /// Returns all daemon session IDs currently persisted across every workspace in `TERMINAL_STATE`.
    pub fn all_persisted_terminal_ids(&self) -> Result<Vec<u64>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(TERMINAL_STATE).map_err(failed)?;
        let mut ids = Vec::new();
        for entry in table.range(TERM_META_PREFIX..).map_err(failed)? {
            let (k, v) = entry.map_err(failed)?;
            if !k.value().starts_with(TERM_META_PREFIX) {
                break;
            }
            if let Ok(state) = serde_json::from_slice::<FolderTerminals>(v.value()) {
                for saved in state.tabs {
                    if saved.id > 0 && !ids.contains(&saved.id) {
                        ids.push(saved.id);
                    }
                }
            }
        }
        Ok(ids)
    }
}
