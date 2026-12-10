//! `CLI_HISTORY`: saved headless-CLI conversations, so a closed or evicted CLI chat can be
//! read again and resumed with the CLI's own conversation id. Bounded per store and per
//! entry; holds the conversation's text and ids, never the credential it ran on.
use std::path::{Path, PathBuf};

use anyhow::Result;
use redb::{ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition};
use serde::{Deserialize, Serialize};

use super::{Store, failed, key};

pub(super) const CLI_HISTORY: TableDefinition<&str, &[u8]> = TableDefinition::new("cli_history");

/// Most entries kept in one store; the oldest unarchived ones go first.
pub const MAX_CLI_HISTORY: usize = 200;
/// Most bytes one saved entry takes; its oldest turns go first.
pub const MAX_CLI_ENTRY_BYTES: usize = 256 << 10;
/// Most bytes kept of one prompt or one reply.
pub const MAX_CLI_TEXT_BYTES: usize = 64 << 10;

/// One turn of a saved CLI conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliHistoryTurn {
    pub prompt: String,
    pub reply: String,
    /// How the turn ended: `done`, `stopped` or `failed`.
    pub outcome: String,
}

/// One saved CLI conversation of a workspace folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliHistoryEntry {
    pub id: String,
    /// The folder's store key ([`Store::cli_history`] lists one folder's entries).
    pub workspace: String,
    /// Where the CLI ran: its resume works from there.
    pub cwd: PathBuf,
    /// The CLI's executable name (`claude`, `codex`…).
    pub provider: String,
    /// The CLI's own conversation id.
    pub resume: Option<String>,
    pub title: String,
    pub turns: Vec<CliHistoryTurn>,
    pub created: u64,
    pub updated: u64,
    pub archived: bool,
}

impl CliHistoryEntry {
    /// The store key of `folder`, as [`Self::workspace`] holds it.
    pub fn workspace_key(folder: &Path) -> String {
        key(folder)
    }

    /// Cuts the entry to the store's bounds: each text to [`MAX_CLI_TEXT_BYTES`], then the
    /// oldest turns until the whole fits [`MAX_CLI_ENTRY_BYTES`]. The newest turn stays.
    #[must_use]
    pub fn bounded(mut self) -> Self {
        cut(&mut self.title);
        let mut turns = std::mem::take(&mut self.turns);
        let mut bytes = serde_json::to_vec(&self).map_or(usize::MAX, |row| row.len());
        let mut kept = 0;
        for turn in turns.iter_mut().rev() {
            cut(&mut turn.prompt);
            cut(&mut turn.reply);
            cut(&mut turn.outcome);
            let encoded = serde_json::to_vec(turn).map_or(usize::MAX, |row| row.len());
            let next = bytes
                .saturating_add(encoded)
                .saturating_add(usize::from(kept > 0));
            if kept > 0 && next > MAX_CLI_ENTRY_BYTES {
                break;
            }
            bytes = next;
            kept += 1;
        }
        turns.drain(..turns.len() - kept);
        self.turns = turns;
        self
    }
}

/// Limits both the UTF-8 text and its escaped JSON representation, keeping the cut marker
/// within the field's bound even if the input is mostly control characters.
fn cut(text: &mut String) {
    let mut size = 0;
    let mut end = 0;
    for (at, c) in text.char_indices() {
        let bytes = match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            c if c < ' ' => 6,
            c => c.len_utf8(),
        };
        size += bytes;
        if size <= MAX_CLI_TEXT_BYTES - '…'.len_utf8() {
            end = at + c.len_utf8();
        }
        if size > MAX_CLI_TEXT_BYTES {
            text.truncate(end);
            text.push('…');
            break;
        }
    }
}

impl Store {
    /// Saves `entry` (bounded), replacing the one with its id, and prunes the table to
    /// [`MAX_CLI_HISTORY`] in the same transaction.
    pub fn save_cli_history(&self, entry: &CliHistoryEntry) -> Result<()> {
        let entry = entry.clone().bounded();
        let encoded = serde_json::to_vec(&entry).map_err(failed)?;
        anyhow::ensure!(
            encoded.len() <= MAX_CLI_ENTRY_BYTES,
            "CLI history metadata exceeds the saved entry limit"
        );
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(CLI_HISTORY).map_err(failed)?;
            table
                .insert(entry.id.as_str(), encoded.as_slice())
                .map_err(failed)?;
            if table.len().map_err(failed)? > MAX_CLI_HISTORY as u64 {
                let mut all = Vec::new();
                for item in table.iter().map_err(failed)? {
                    let (k, v) = item.map_err(failed)?;
                    let stamp = serde_json::from_slice::<CliHistoryEntry>(v.value())
                        .map_or((false, 0), |e| (e.archived, e.updated));
                    all.push((k.value().to_owned(), stamp));
                }
                // Unarchived first, oldest first: those are the ones to drop.
                all.sort_by_key(|(_, (archived, updated))| (*archived, *updated));
                let excess = all.len() - MAX_CLI_HISTORY;
                for (id, _) in all.into_iter().take(excess) {
                    table.remove(id.as_str()).map_err(failed)?;
                }
            }
        }
        write.commit().map_err(failed)
    }

    /// `folder`'s saved CLI conversations, newest first. Unreadable rows are skipped.
    pub fn cli_history(&self, folder: &Path) -> Result<Vec<CliHistoryEntry>> {
        let workspace = key(folder);
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(CLI_HISTORY).map_err(failed)?;
        let mut out = Vec::new();
        for item in table.iter().map_err(failed)? {
            let (_, v) = item.map_err(failed)?;
            if let Ok(entry) = serde_json::from_slice::<CliHistoryEntry>(v.value())
                && entry.workspace == workspace
            {
                out.push(entry);
            }
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    /// Archives or restores entry `id`. Returns whether it exists.
    pub fn set_cli_history_archived(&self, id: &str, archived: bool) -> Result<bool> {
        let write = self.db.begin_write().map_err(failed)?;
        let found = {
            let mut table = write.open_table(CLI_HISTORY).map_err(failed)?;
            let entry = table
                .get(id)
                .map_err(failed)?
                .and_then(|v| serde_json::from_slice::<CliHistoryEntry>(v.value()).ok());
            match entry {
                Some(mut entry) => {
                    entry.archived = archived;
                    let encoded = serde_json::to_vec(&entry).map_err(failed)?;
                    table.insert(id, encoded.as_slice()).map_err(failed)?;
                    true
                }
                None => false,
            }
        };
        write.commit().map_err(failed)?;
        Ok(found)
    }

    /// Deletes entry `id`. Returns whether it existed.
    pub fn remove_cli_history(&self, id: &str) -> Result<bool> {
        let write = self.db.begin_write().map_err(failed)?;
        let found = write
            .open_table(CLI_HISTORY)
            .map_err(failed)?
            .remove(id)
            .map_err(failed)?
            .is_some();
        write.commit().map_err(failed)?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests;
