//! Local `redb` state store shared across windows (`ConcurrencyMode::MultiWriter`).

mod checkpoint;
mod cli_history;
mod plugins;
pub use checkpoint::{CliCheckpoint, EditorCheckpoint};
use cli_history::CLI_HISTORY;
pub use cli_history::{CliHistoryEntry, CliHistoryTurn, MAX_CLI_HISTORY};
mod recent;
mod terminals;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
pub use plugins::{Grant, PluginScope};
use recent::RECENT;
pub use recent::{MAX_RECENT_ENTRIES, RecentEntry, RecentKind};
use redb::{
    CompactionError, CompactionMode, ConcurrencyMode, Database, ReadableDatabase, ReadableTable,
    TableDefinition,
};
use serde::{Deserialize, Serialize};

const TRUST: TableDefinition<&str, u64> = TableDefinition::new("trust");
pub(super) const SESSION: TableDefinition<&str, &[u8]> = TableDefinition::new("session");
pub(super) const PLUGIN_KV: TableDefinition<&str, &[u8]> = TableDefinition::new("plugin_kv");
pub(super) const PLUGIN_GRANTS: TableDefinition<&str, &[u8]> =
    TableDefinition::new("plugin_grants");
const CHOICES: TableDefinition<&str, &str> = TableDefinition::new("choices");
pub(super) const TERMINAL_STATE: TableDefinition<&str, &[u8]> =
    TableDefinition::new("terminal_state");

const STORE_CACHE_BYTES: usize = 4 << 20;
pub(super) const TERM_META_PREFIX: &str = "meta:";
pub(super) const TERM_SNAP_PREFIX: &str = "snap:";
pub(super) const SNAP_HEADER_BYTES: usize = 8;
const NEVER_PREFIX: &str = "never:";
const SERVER_PREFIX: &str = "lsp.server.";

pub const PLUGIN_STORAGE_BYTES: usize = 1 << 20;
pub const TERMINAL_SNAPSHOT_BYTES: usize = 256 << 10;
pub const MAX_TERMINAL_SNAPSHOTS: usize = 64;
/// Minimum `state.redb` file size (`8 MiB`) before exit-time compaction runs.
pub const COMPACT_THRESHOLD_BYTES: u64 = 8 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub cli_chats: Vec<CliCheckpoint>,
    pub active_cli: usize,
    pub split_tab: Option<usize>,
    pub split_ratio: f32,
    pub focused_pane: u8,
    pub editors: std::collections::BTreeMap<PathBuf, EditorCheckpoint>,
    pub tabs: Vec<SessionTab>,
    pub active_tab: usize,
    pub terminals: Vec<String>,
    pub show_terminal: bool,
    pub show_sidebar: bool,
    pub split: bool,
    pub side_view: String,
    pub side_width: Option<f32>,
    pub terminal_height: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SessionTab {
    Editor(PathBuf),
    Diff { path: PathBuf, staged: bool },
    Web(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTerminal {
    pub id: u64,
    pub group_id: u64,
    pub custom_title: Option<String>,
    pub title: String,
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderTerminals {
    pub tabs: Vec<SavedTerminal>,
    pub active: usize,
}

pub struct Store {
    pub(super) db: Database,
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn clean_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        out
    }
}

pub(crate) fn canonical_or_clean(folder: &Path) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| clean_lexical(folder))
}

pub(crate) fn key(folder: &Path) -> String {
    canonical_or_clean(folder).to_string_lossy().into_owned()
}

pub(super) fn failed(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("the state store failed: {err}")
}

fn is_damaged(err: &redb::Error) -> bool {
    matches!(
        err,
        redb::Error::Corrupted(_)
            | redb::Error::UpgradeRequired(_)
            | redb::Error::TableTypeMismatch(_)
            | redb::Error::TypeDefinitionChanged(_)
            | redb::Error::TableIsMultimap(_)
            | redb::Error::TableIsNotMultimap(_)
    ) || matches!(
        err,
        redb::Error::Io(io)
            if matches!(
                io.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
            )
    )
}

fn has_table<K: redb::Key + 'static, V: redb::Value + 'static>(
    read: &redb::ReadTransaction,
    def: TableDefinition<K, V>,
) -> Result<bool, redb::Error> {
    match read.open_table(def) {
        Ok(_) => Ok(true),
        Err(redb::TableError::TableDoesNotExist(_)) => Ok(false),
        Err(err) => Err(err.into()),
    }
}

fn all_tables_exist(db: &Database) -> Result<bool, redb::Error> {
    let read = db.begin_read()?;
    Ok(has_table(&read, TRUST)?
        && has_table(&read, SESSION)?
        && has_table(&read, PLUGIN_KV)?
        && has_table(&read, PLUGIN_GRANTS)?
        && has_table(&read, CHOICES)?
        && has_table(&read, TERMINAL_STATE)?
        && has_table(&read, RECENT)?
        && has_table(&read, CLI_HISTORY)?)
}

fn aside_path(home: &Path) -> PathBuf {
    let base = home.join("state.redb.bad");
    if !base.exists() {
        return base;
    }
    for n in 1u64..=64 {
        let candidate = home.join(format!("state.redb.bad.{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    home.join(format!("state.redb.bad.{}", now()))
}

impl Store {
    pub fn open(home: &Path) -> Result<(Self, Option<String>)> {
        std::fs::create_dir_all(home).map_err(failed)?;
        crate::set_private_dir_mode(home);
        let path = home.join("state.redb");
        match Self::create(&path) {
            Ok(store) => Ok((store, None)),
            Err(redb::Error::DatabaseAlreadyOpen) => {
                bail!("the state store is in use by a program that does not share it")
            }
            Err(first) if path.exists() && is_damaged(&first) => {
                let aside = aside_path(home);
                std::fs::rename(&path, &aside)
                    .with_context(|| format!("could not set aside {}", path.display()))?;
                let store = Self::create(&path).map_err(failed)?;
                Ok((
                    store,
                    Some(format!(
                        "The saved state could not be read ({first}); it was moved to {}",
                        aside.display()
                    )),
                ))
            }
            Err(err) => Err(failed(err)),
        }
    }

    fn create(path: &Path) -> Result<Self, redb::Error> {
        let db = Database::builder()
            .set_cache_size(STORE_CACHE_BYTES)
            .set_concurrency_mode(ConcurrencyMode::MultiWriter)
            .create(path)?;
        if !all_tables_exist(&db)? {
            let write = db.begin_write()?;
            write.open_table(TRUST)?;
            write.open_table(SESSION)?;
            write.open_table(PLUGIN_KV)?;
            write.open_table(PLUGIN_GRANTS)?;
            write.open_table(CHOICES)?;
            write.open_table(TERMINAL_STATE)?;
            write.open_table(RECENT)?;
            write.open_table(CLI_HISTORY)?;
            write.commit()?;
        }
        Ok(Self { db })
    }

    pub fn is_trusted(&self, folder: &Path) -> Result<bool> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(TRUST).map_err(failed)?;
        let canon = canonical_or_clean(folder);
        for ancestor in canon.ancestors() {
            let k = ancestor.to_string_lossy();
            if table.get(k.as_ref()).map_err(failed)?.is_some() {
                return Ok(true);
            }
        }
        let lexical = clean_lexical(folder);
        if lexical != canon {
            for ancestor in lexical.ancestors() {
                let k = ancestor.to_string_lossy();
                if table.get(k.as_ref()).map_err(failed)?.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn trust(&self, folder: &Path) -> Result<()> {
        let write = self.db.begin_write().map_err(failed)?;
        write
            .open_table(TRUST)
            .map_err(failed)?
            .insert(key(folder).as_str(), now())
            .map_err(failed)?;
        write.commit().map_err(failed)
    }

    pub fn session(&self, folder: &Path) -> Result<Option<Session>> {
        self.workspace_session(&crate::WorkspaceSpec::SingleFolder(folder.to_owned()))
    }

    pub fn save_session(&self, folder: &Path, session: &Session) -> Result<()> {
        self.save_workspace_state(
            &crate::WorkspaceSpec::SingleFolder(folder.to_owned()),
            Some(session),
            None,
        )
    }

    pub fn choice(&self, name: &str) -> Result<Option<String>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(CHOICES).map_err(failed)?;
        let found = table.get(name).map_err(failed)?;
        Ok(found.map(|value| value.value().to_owned()))
    }

    pub fn set_choice(&self, name: &str, value: Option<&str>) -> Result<()> {
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(CHOICES).map_err(failed)?;
            match value {
                Some(v) => table.insert(name, v).map_err(failed)?,
                None => table.remove(name).map_err(failed)?,
            };
        }
        write.commit().map_err(failed)
    }

    pub fn never(&self, never_key: &str) -> bool {
        self.choice(&format!("{NEVER_PREFIX}{never_key}"))
            .is_ok_and(|found| found.is_some())
    }

    pub fn set_never(&self, never_key: &str) -> Result<()> {
        self.set_choice(&format!("{NEVER_PREFIX}{never_key}"), Some("1"))
    }

    pub fn server_choice(&self, file_key: &str) -> Option<String> {
        self.choice(&format!("{SERVER_PREFIX}{file_key}"))
            .ok()
            .flatten()
    }

    pub fn set_server_choice(&self, file_key: &str, command_line: &str) -> Result<()> {
        self.set_choice(&format!("{SERVER_PREFIX}{file_key}"), Some(command_line))
    }

    pub fn compact(&mut self) -> Result<bool> {
        match self.db.compact(CompactionMode::Balanced) {
            Ok(shrunk) => Ok(shrunk),
            Err(
                CompactionError::TransactionInProgress
                | CompactionError::PersistentSavepointExists
                | CompactionError::EphemeralSavepointExists,
            ) => Ok(false),
            Err(err) => Err(failed(err)),
        }
    }

    /// Runs `compact()` only when `<home>/state.redb` has grown to at least `min_bytes`.
    pub fn compact_if_over(&mut self, home: &Path, min_bytes: u64) -> Result<bool> {
        let len = std::fs::metadata(home.join("state.redb")).map_or(0, |m| m.len());
        if len < min_bytes {
            return Ok(false);
        }
        self.compact()
    }
}
