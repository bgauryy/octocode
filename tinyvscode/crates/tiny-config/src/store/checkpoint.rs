//! Versioned editor metadata with content-addressed draft blobs in the same transaction.
use super::{SESSION, Session, failed};
use anyhow::{Result, ensure};
use redb::ReadableTable;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::SystemTime};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CliCheckpoint {
    pub provider: String,
    pub resume: Option<String>,
    pub draft: String,
    pub interrupted: bool,
    /// The tab's saved conversation ([`super::CliHistoryEntry::id`]); its turns come back
    /// from there.
    #[serde(default)]
    pub history: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorCheckpoint {
    pub cursor: Option<usize>,
    pub selection: Option<(usize, usize)>,
    pub scroll_y: f32,
    pub baseline: Option<(Option<SystemTime>, u64)>,
    pub blob: Option<String>,
    #[serde(skip)]
    pub draft: Option<Arc<str>>,
}

pub(super) fn encode(write: &redb::WriteTransaction, session: &Session) -> Result<Vec<u8>> {
    let mut manifest = session.clone();
    let mut table = write.open_table(SESSION).map_err(failed)?;
    for state in manifest.editors.values_mut() {
        state.blob = if let Some(text) = &state.draft {
            let key = format!("draft:{}", hex::encode(Sha256::digest(text.as_bytes())));
            if table.get(key.as_str()).map_err(failed)?.is_none() {
                table
                    .insert(key.as_str(), text.as_bytes())
                    .map_err(failed)?;
            }
            Some(key)
        } else {
            None
        };
    }
    serde_json::to_vec(&manifest).map_err(failed)
}

pub(super) fn decode(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    bytes: &[u8],
) -> Result<Session> {
    let mut session: Session = serde_json::from_slice(bytes).map_err(failed)?;
    for state in session.editors.values_mut() {
        if let Some(key) = &state.blob {
            ensure!(key.starts_with("draft:"), "invalid draft reference");
            let bytes = table
                .get(key.as_str())
                .map_err(failed)?
                .ok_or_else(|| anyhow::anyhow!("recovery draft is missing"))?;
            ensure!(
                format!("draft:{}", hex::encode(Sha256::digest(bytes.value()))) == *key,
                "recovery draft checksum mismatch"
            );
            state.draft = Some(Arc::from(
                std::str::from_utf8(bytes.value()).map_err(failed)?,
            ));
        }
        state.blob = None;
    }
    Ok(session)
}

/// Remove only blobs no committed workspace references, in the publishing transaction.
pub(super) fn collect(write: &redb::WriteTransaction) -> Result<()> {
    use std::collections::HashSet;
    let mut table = write.open_table(SESSION).map_err(failed)?;
    let mut live = HashSet::new();
    let mut blobs = Vec::new();
    for entry in table.iter().map_err(failed)? {
        let (key, value) = entry.map_err(failed)?;
        if key.value().starts_with("draft:") {
            blobs.push(key.value().to_owned());
        } else {
            // An unreadable manifest might still own a blob. Never collect through corruption.
            let session: Session = serde_json::from_slice(value.value()).map_err(failed)?;
            live.extend(
                session
                    .editors
                    .values()
                    .filter_map(|state| state.blob.clone()),
            );
        }
    }
    for key in blobs.into_iter().filter(|key| !live.contains(key)) {
        table.remove(key.as_str()).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
