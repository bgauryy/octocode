//! Low-level `redb` table pruning, idempotency lookup, and `TaskBoard` persistence helpers.

use anyhow::Result;
use redb::ReadableTable;

use super::{A2AMessage, DagTask, MAX_MESSAGES, MSG_TTL_SECS, PEER_TTL_SECS, PeerCard, TaskBoard};

pub(super) fn push_unique(vec: &mut Vec<String>, val: &str) -> bool {
    if vec.iter().any(|x| x == val) {
        return false;
    }
    vec.push(val.to_owned());
    true
}

pub(super) fn prune_expired_peers(
    table: &mut redb::Table<'_, &str, &[u8]>,
    now: u64,
) -> Result<()> {
    let stale: Vec<String> = table
        .iter()?
        .flatten()
        .filter_map(|(k, v)| {
            let expired = serde_json::from_slice::<PeerCard>(v.value())
                .map_or(true, |c| now.saturating_sub(c.updated_at) > PEER_TTL_SECS);
            expired.then(|| k.value().to_owned())
        })
        .collect();
    for id in stale {
        let _ = table.remove(id.as_str())?;
    }
    Ok(())
}

pub(super) fn oldest_peer(table: &redb::Table<'_, &str, &[u8]>) -> Result<Option<String>> {
    let mut oldest: Option<(u64, String)> = None;
    for item in table.iter()? {
        let (k, v) = item?;
        let ts = serde_json::from_slice::<PeerCard>(v.value()).map_or(0, |c| c.updated_at);
        if oldest.as_ref().is_none_or(|(min_ts, _)| ts < *min_ts) {
            oldest = Some((ts, k.value().to_owned()));
        }
    }
    Ok(oldest.map(|(_, id)| id))
}

pub(super) fn prune_messages(table: &mut redb::Table<'_, u64, &[u8]>, now: u64) -> Result<()> {
    let mut ids = Vec::new();
    let mut expired = Vec::new();
    for item in table.iter()? {
        let (k, v) = item?;
        let is_old = serde_json::from_slice::<A2AMessage>(v.value())
            .map_or(true, |m| now.saturating_sub(m.created_at) > MSG_TTL_SECS);
        if is_old {
            expired.push(k.value());
        } else {
            ids.push(k.value());
        }
    }
    for id in expired {
        let _ = table.remove(id)?;
    }
    let overflow = ids.len().saturating_sub(MAX_MESSAGES - 1);
    for id in ids.into_iter().take(overflow) {
        let _ = table.remove(id)?;
    }
    Ok(())
}

pub(super) fn find_idempotent(
    table: &redb::Table<'_, u64, &[u8]>,
    from: &str,
    key: &str,
) -> Result<Option<A2AMessage>> {
    for item in table.iter()? {
        let (_, v) = item?;
        if let Ok(m) = serde_json::from_slice::<A2AMessage>(v.value())
            && m.from == from
            && m.key.as_deref() == Some(key)
        {
            return Ok(Some(m));
        }
    }
    Ok(None)
}

pub(super) fn load_board<T>(table: &T) -> Result<TaskBoard>
where
    T: ReadableTable<&'static str, &'static [u8]>,
{
    let mut board = TaskBoard::default();
    for item in table.iter()? {
        let (_, v) = item?;
        if let Ok(task) = serde_json::from_slice::<DagTask>(v.value()) {
            board.tasks.insert(task.id.clone(), task);
        }
    }
    Ok(board)
}

pub(super) fn save_board(
    table: &mut redb::Table<'_, &str, &[u8]>,
    board: &TaskBoard,
) -> Result<()> {
    let existing: Vec<String> = table
        .iter()?
        .flatten()
        .map(|(k, _)| k.value().to_owned())
        .collect();
    for key in existing {
        if !board.tasks.contains_key(&key) {
            let _ = table.remove(key.as_str())?;
        }
    }
    for (id, task) in &board.tasks {
        table.insert(id.as_str(), serde_json::to_vec(task)?.as_slice())?;
    }
    Ok(())
}
