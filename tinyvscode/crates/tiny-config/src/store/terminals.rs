use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use redb::{ReadableDatabase, ReadableTable};

use super::{
    FolderTerminals, MAX_TERMINAL_SNAPSHOTS, SNAP_HEADER_BYTES, Store, TERM_META_PREFIX,
    TERM_SNAP_PREFIX, TERMINAL_SNAPSHOT_BYTES, TERMINAL_STATE, failed, key,
};

const TERM_SNAP_SEQ_PREFIX: &str = "snap_seq:";
const SNAP_GZIP_MAGIC: &[u8; 4] = b"TGZ1";

fn encode_snapshot_payload(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() >= 128 {
        let mut out = Vec::with_capacity(SNAP_GZIP_MAGIC.len() + bytes.len() / 2);
        out.extend_from_slice(SNAP_GZIP_MAGIC);
        let mut gz = GzEncoder::new(&mut out, Compression::fast());
        if gz.write_all(bytes).is_ok() && gz.finish().is_ok() && out.len() < bytes.len() {
            return out;
        }
    }
    bytes.to_vec()
}

fn decode_snapshot_payload(payload: &[u8]) -> Result<Vec<u8>> {
    if let Some(compressed) = payload.strip_prefix(SNAP_GZIP_MAGIC) {
        let mut decoded = Vec::new();
        GzDecoder::new(compressed)
            .take((TERMINAL_SNAPSHOT_BYTES + 1) as u64)
            .read_to_end(&mut decoded)
            .map_err(failed)?;
        if decoded.len() > TERMINAL_SNAPSHOT_BYTES {
            bail!(
                "decompressed terminal snapshot ({} bytes) exceeds cap ({TERMINAL_SNAPSHOT_BYTES} bytes)",
                decoded.len()
            );
        }
        return Ok(decoded);
    }
    if payload.len() > TERMINAL_SNAPSHOT_BYTES {
        bail!(
            "terminal snapshot ({} bytes) exceeds cap ({TERMINAL_SNAPSHOT_BYTES} bytes)",
            payload.len()
        );
    }
    Ok(payload.to_vec())
}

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
        decode_snapshot_payload(&raw[SNAP_HEADER_BYTES..]).map(Some)
    }

    pub fn save_terminal_snapshot(&self, id: u64, bytes: &[u8]) -> Result<()> {
        if bytes.len() > TERMINAL_SNAPSHOT_BYTES {
            bail!(
                "terminal snapshot ({} bytes) exceeds cap ({TERMINAL_SNAPSHOT_BYTES} bytes)",
                bytes.len()
            );
        }
        let encoded = encode_snapshot_payload(bytes);
        let full = format!("{TERM_SNAP_PREFIX}{id}");
        let seq_key = format!("{TERM_SNAP_SEQ_PREFIX}{id}");
        let id_str = id.to_string();
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(TERMINAL_STATE).map_err(failed)?;
            let mut entries: Vec<(u64, String)> = Vec::new();
            let mut max_seq = 0u64;
            for entry in table.range(TERM_SNAP_SEQ_PREFIX..).map_err(failed)? {
                let (other, stored) = entry.map_err(failed)?;
                let Some(other_id) = other.value().strip_prefix(TERM_SNAP_SEQ_PREFIX) else {
                    break;
                };
                let seq = stored
                    .value()
                    .get(..SNAP_HEADER_BYTES)
                    .and_then(|hdr| <[u8; SNAP_HEADER_BYTES]>::try_from(hdr).ok())
                    .map_or(0, u64::from_be_bytes);
                max_seq = max_seq.max(seq);
                if other_id != id_str {
                    entries.push((seq, other_id.to_owned()));
                }
            }
            let now_ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
            let seq = now_ns.max(max_seq.saturating_add(1));
            let seq_bytes = seq.to_be_bytes();
            let mut record = Vec::with_capacity(SNAP_HEADER_BYTES + encoded.len());
            record.extend_from_slice(&seq_bytes);
            record.extend_from_slice(&encoded);
            table
                .insert(full.as_str(), record.as_slice())
                .map_err(failed)?;
            table
                .insert(seq_key.as_str(), seq_bytes.as_slice())
                .map_err(failed)?;

            if entries.len() >= MAX_TERMINAL_SNAPSHOTS {
                entries.sort_unstable_by_key(|a| a.0);
                let excess = entries.len() + 1 - MAX_TERMINAL_SNAPSHOTS;
                for (_, stale_id) in entries.into_iter().take(excess) {
                    let stale_snap = format!("{TERM_SNAP_PREFIX}{stale_id}");
                    let stale_seq = format!("{TERM_SNAP_SEQ_PREFIX}{stale_id}");
                    table.remove(stale_snap.as_str()).map_err(failed)?;
                    table.remove(stale_seq.as_str()).map_err(failed)?;
                }
            }
        }
        write.commit().map_err(failed)
    }

    pub fn remove_terminal_snapshot(&self, id: u64) -> Result<()> {
        let full = format!("{TERM_SNAP_PREFIX}{id}");
        let seq_key = format!("{TERM_SNAP_SEQ_PREFIX}{id}");
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(TERMINAL_STATE).map_err(failed)?;
            table.remove(full.as_str()).map_err(failed)?;
            table.remove(seq_key.as_str()).map_err(failed)?;
        }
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
