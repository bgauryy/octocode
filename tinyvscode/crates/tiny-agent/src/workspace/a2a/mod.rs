//! Shared repository-scoped `redb` `Agent2Agent` (`A2AHub`) store: peer presence (`PeerCard`),
//! correlated messages (`A2AMessage`), between-round inbox delivery, and persistent DAG `TaskBoard`.

pub mod dag;
mod messages;
pub mod scope;
mod store;
pub mod types;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use redb::{
    ConcurrencyMode, Database, ReadableDatabase, ReadableTable, ReadableTableMetadata,
    TableDefinition,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::memory::looks_like_secret;
pub use dag::{DagTask, TaskBoard, TaskStatus, task_item_schema};
use messages::extract_strings;
pub use scope::{coordination_root, worktree_label};
use store::{load_board, oldest_peer, prune_expired_peers, save_board};
pub use types::{A2AMessage, MessageKind, PeerCard, PeerStatus, ReplyOutcome, peer_schema, schema};

const PEERS: TableDefinition<&str, &[u8]> = TableDefinition::new("a2a_peers_v1");
const MESSAGES: TableDefinition<u64, &[u8]> = TableDefinition::new("a2a_messages_v1");
const TASKS: TableDefinition<&str, &[u8]> = TableDefinition::new("a2a_tasks_v1");
const META: TableDefinition<&str, u64> = TableDefinition::new("a2a_meta_v1");

pub const PEER_TTL_SECS: u64 = 600;
const MSG_TTL_SECS: u64 = 86_400;
const MAX_PEERS: usize = 32;
const MAX_MESSAGES: usize = 256;
const MAX_SUMMARY_CHARS: usize = 2_048;

pub struct PeerContext<'a> {
    pub id: &'a str,
    pub role: &'a str,
    pub model: Option<&'a str>,
    pub secret: Option<&'a str>,
}

pub struct A2AHub {
    pub(super) db: Database,
    coord_root: PathBuf,
    worktree: String,
}

pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl A2AHub {
    pub fn open(personal_home: &Path, workspace_root: &Path) -> Result<Self> {
        let coord_root = coordination_root(workspace_root);
        let worktree = worktree_label(&coord_root, workspace_root);
        let dir = personal_home.join("agent-a2a");
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        let hash = hex::encode(Sha256::digest(coord_root.to_string_lossy().as_bytes()));
        let db_path = dir.join(format!("{}.redb", &hash[..32]));
        let db = Database::builder()
            .set_concurrency_mode(ConcurrencyMode::MultiWriter)
            .create(&db_path)
            .context("Could not open repository A2A hub")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&db_path, fs::Permissions::from_mode(0o600));
        }
        Ok(Self {
            db,
            coord_root,
            worktree,
        })
    }

    pub fn touch_peer(
        &self,
        peer: &PeerContext<'_>,
        status: Option<PeerStatus>,
        task: Option<&str>,
        paths: Option<&[String]>,
    ) -> Result<PeerCard> {
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let card;
        {
            let mut table = txn.open_table(PEERS)?;
            prune_expired_peers(&mut table, now)?;
            let prior = table
                .get(peer.id)?
                .and_then(|g| serde_json::from_slice::<PeerCard>(g.value()).ok());
            card = PeerCard {
                id: peer.id.to_owned(),
                role: peer.role.to_owned(),
                model: peer
                    .model
                    .map(str::to_owned)
                    .or_else(|| prior.as_ref().and_then(|p| p.model.clone())),
                worktree: self.worktree.clone(),
                status: status
                    .or_else(|| prior.as_ref().map(|p| p.status))
                    .unwrap_or_default(),
                task: task
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| prior.as_ref().and_then(|p| p.task.clone())),
                paths: paths.map_or_else(
                    || prior.map_or_else(Vec::new, |p| p.paths),
                    |list| {
                        list.iter()
                            .map(|p| dag::clean_path(p))
                            .filter(|p| !p.is_empty())
                            .collect()
                    },
                ),
                updated_at: now,
            };
            if usize::try_from(table.len()?).unwrap_or(usize::MAX) >= MAX_PEERS
                && table.get(peer.id)?.is_none()
                && let Some(oldest) = oldest_peer(&table)?
            {
                let _ = table.remove(oldest.as_str())?;
            }
            table.insert(peer.id, serde_json::to_vec(&card)?.as_slice())?;
        }
        txn.commit()?;
        Ok(card)
    }

    pub fn remove_peer(&self, peer_id: &str) {
        if let Ok(txn) = self.db.begin_write() {
            if let Ok(mut table) = txn.open_table(PEERS) {
                let _ = table.remove(peer_id);
            }
            let _ = txn.commit();
        }
    }

    pub fn execute(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        let action = args["action"].as_str().unwrap_or("peers");
        match action {
            "peers" => self.exec_peers(peer, args),
            "send" => self.exec_send(peer, args),
            "inbox" => self.exec_inbox(peer, args),
            "reply" => self.exec_reply(peer, args),
            "tasks" => self.exec_tasks(peer, args),
            other => bail!("Unsupported `a2a` action `{other}`"),
        }
    }

    fn exec_peers(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        let status = args
            .get("status")
            .map(|v| serde_json::from_value::<PeerStatus>(v.clone()))
            .transpose()
            .context("Invalid peer `status`")?;
        let task = args.get("task").and_then(Value::as_str);
        if let Some(t) = task {
            ensure!(
                !looks_like_secret(t, peer.secret),
                "Refusing to publish secret in peer `task`"
            );
        }
        let paths = extract_strings(args.get("paths"));
        let self_card = self.touch_peer(
            peer,
            status,
            task,
            args.get("paths").map(|_| paths.as_slice()),
        )?;
        Ok(json!({
            "repo": self.coord_root,
            "self": self_card,
            "peers": self.live_peers()?,
        }))
    }

    pub fn exec_tasks(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        if let Some(raw_tasks) = args.get("tasks").and_then(Value::as_array) {
            for item in raw_tasks {
                ensure!(
                    !looks_like_secret(&item.to_string(), peer.secret),
                    "Refusing to store secrets in task DAG"
                );
            }
        }
        let txn = self.db.begin_write()?;
        let out;
        {
            let mut table = txn.open_table(TASKS)?;
            let mut board = load_board(&table)?;
            out = board.apply(args, Some(peer.id))?;
            save_board(&mut table, &board)?;
        }
        txn.commit()?;
        Ok(out)
    }

    pub fn context_digest(&self, caller: &str) -> Result<Value> {
        let peers = self.live_peers()?;
        let txn = self.db.begin_read()?;
        let unread = txn.open_table(MESSAGES).map_or(0usize, |t| {
            t.iter()
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|(_, v)| serde_json::from_slice::<A2AMessage>(v.value()).ok())
                .filter(|m| m.is_unread_for(caller))
                .count()
        });
        let ready = txn
            .open_table(TASKS)
            .ok()
            .and_then(|t| load_board(&t).ok())
            .map_or_else(Vec::new, |b| b.ready_ids());
        Ok(json!({
            "self": caller,
            "worktree": self.worktree,
            "peers": peers,
            "unreadCount": unread,
            "readyTasks": ready,
        }))
    }

    fn live_peers(&self) -> Result<Vec<PeerCard>> {
        let now = now_secs();
        let txn = self.db.begin_read()?;
        let Ok(table) = txn.open_table(PEERS) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for item in table.iter()? {
            let (_, v) = item?;
            if let Ok(card) = serde_json::from_slice::<PeerCard>(v.value())
                && now.saturating_sub(card.updated_at) <= PEER_TTL_SECS
            {
                out.push(card);
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
