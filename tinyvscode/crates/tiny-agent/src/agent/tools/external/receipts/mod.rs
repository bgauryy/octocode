//! MCP result receipts and 1-hour hot-schema recency tracking across turns and restarts.
use super::{BTreeMap, Value, json};
use crate::direct::Message;
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub(in crate::agent) const RECEIPT: &str = "tinyeditor/mcpSchema";
/// Sliding window (`1 hour`, aligned with Anthropic `1h` prompt-cache TTL) for promoting
/// recently used deferred MCP tool `inputSchema`s into `mcp:hot_schemas`.
pub(in crate::agent) const HOT_TTL_SECS: u64 = 3_600;
const REFRESH_GRANULARITY_SECS: u64 = 60;
const MAX_HOT_ENTRIES: usize = 4_096;

static HOT_USAGE: LazyLock<Mutex<BTreeMap<(String, String), u64>>> = LazyLock::new(Mutex::default);

struct Entry {
    server: String,
    tool: String,
    revision: String,
}

#[derive(Default)]
pub(super) struct Receipts {
    entries: BTreeMap<String, Entry>,
}

pub(in crate::agent) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Records an MCP or plugin tool invocation in the workspace-scoped 1-hour hot cache.
pub(in crate::agent) fn record_hot_use(cwd: &str, revision: &str, now_secs: u64) {
    if cwd.is_empty() || revision.is_empty() {
        return;
    }
    let mut guard = HOT_USAGE.lock().expect("hot MCP usage cache");
    if guard.len() >= MAX_HOT_ENTRIES {
        guard.retain(|_, ts| now_secs.saturating_sub(*ts) <= HOT_TTL_SECS);
        if guard.len() >= MAX_HOT_ENTRIES
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
    }
    let slot = guard
        .entry((cwd.to_owned(), revision.to_owned()))
        .or_insert(0);
    *slot = (*slot).max(now_secs);
}

/// Returns all `revision -> used_at` entries in `cwd` used within [`HOT_TTL_SECS`] of `now_secs`.
pub(in crate::agent) fn hot_in_workspace(cwd: &str, now_secs: u64) -> BTreeMap<String, u64> {
    let guard = HOT_USAGE.lock().expect("hot MCP usage cache");
    guard
        .iter()
        .filter(|((dir, _), ts)| dir == cwd && now_secs.saturating_sub(**ts) <= HOT_TTL_SECS)
        .map(|((_, rev), ts)| (rev.clone(), *ts))
        .collect()
}

/// Extracts `revision -> used_at` entries from a saved/live session `history`:
/// - Any receipt with `usedAt` within [`HOT_TTL_SECS`] of `now_secs` (even before a checkpoint).
/// - Any receipt positioned *after* the latest [`Message::Checkpoint`] so active uncompacted
///   conversations never drop a promoted schema mid-session.
pub(in crate::agent) fn hot_from_history(
    history: &[Message],
    now_secs: u64,
) -> BTreeMap<String, u64> {
    let post_checkpoint = history
        .iter()
        .rposition(|m| matches!(m, Message::Checkpoint { .. }))
        .map_or(0, |idx| idx + 1);
    let mut hot = BTreeMap::new();
    for (idx, row) in history.iter().enumerate() {
        let Message::ToolExchange { display, .. } = row else {
            continue;
        };
        let in_active_window = idx >= post_checkpoint;
        for event in display.iter() {
            let Some(meta) = receipt_from_event(event) else {
                continue;
            };
            let Some(rev) = meta["revision"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let used_at = event["usedAt"].as_u64();
            let recent = used_at.is_some_and(|ts| now_secs.saturating_sub(ts) <= HOT_TTL_SECS);
            if recent || in_active_window {
                let rank = used_at.unwrap_or(now_secs);
                let entry = hot.entry(rev.to_owned()).or_insert(0);
                *entry = (*entry).max(rank);
            }
        }
    }
    hot
}

fn receipt_from_event(event: &Value) -> Option<&Value> {
    if event["sessionUpdate"] == RECEIPT
        || (event["sessionUpdate"] == "tool_call_update" && event["status"] == "completed")
    {
        event["_meta"].get(RECEIPT)
    } else {
        None
    }
}

fn receipt_events(history: &[Message]) -> impl Iterator<Item = &Value> {
    history
        .iter()
        .rev()
        .filter_map(|row| match row {
            Message::ToolExchange { display, .. } => Some(display),
            _ => None,
        })
        .flat_map(|display| display.iter().rev())
        .filter(|event| receipt_from_event(event).is_some())
}

#[cfg(test)]
fn receipts(history: &[Message]) -> impl Iterator<Item = &Value> {
    receipt_events(history).filter_map(receipt_from_event)
}

/// Commit a completed call's identity and `usedAt` timestamp even when the next inference fails.
/// Repeating the same tool within [`REFRESH_GRANULARITY_SECS`] costs zero extra journal writes.
pub(in crate::agent) fn persist(
    journal: &crate::direct::history::History,
    sid: &str,
    cwd: &str,
    model: &str,
    history: &mut Vec<Message>,
    event: &mut Value,
) {
    if event["sessionUpdate"] != "tool_call_update" || event["status"] != "completed" {
        return;
    }
    let Some(raw) = event["_meta"].get(RECEIPT).cloned() else {
        return;
    };
    let now_secs = now_unix_secs();
    if let Some(rev) = raw["revision"].as_str() {
        record_hot_use(cwd, rev, now_secs);
    }
    let needs_write = match receipt_events(history).next() {
        Some(prev) if receipt_from_event(prev) == Some(&raw) => prev["usedAt"]
            .as_u64()
            .is_some_and(|ts| now_secs.saturating_sub(ts) >= REFRESH_GRANULARITY_SECS),
        _ => true,
    };
    if needs_write {
        history.push(Message::ToolExchange {
            rows: vec![],
            display: vec![
                json!({"sessionUpdate":RECEIPT,"usedAt":now_secs,"_meta":{(RECEIPT):raw}}),
            ]
            .into(),
        });
        if journal.write_turn(sid, cwd, history, model).is_err() {
            // Keep the original terminal metadata so the final turn commit can retry its write.
            history.pop();
            return;
        }
    }
    if let Some(meta) = event["_meta"].as_object_mut() {
        meta.remove(RECEIPT);
    }
}

impl Receipts {
    pub(super) fn insert_digest(&mut self, key: &str, server: &str, tool: &str, revision: &str) {
        self.entries.insert(
            key.to_owned(),
            Entry {
                server: server.into(),
                tool: tool.into(),
                revision: revision.into(),
            },
        );
    }

    pub(super) fn remove_server(&mut self, server: &str) {
        self.entries.retain(|_, item| item.server != server);
    }

    pub(super) fn revision(&self, name: &str) -> Option<&str> {
        self.entries.get(name).map(|entry| entry.revision.as_str())
    }
}

impl super::Catalog {
    pub(in crate::agent) fn public_label(&self, name: &str) -> Option<String> {
        let entry = self.receipts.entries.get(name)?;
        Some(format!("{} · {}", entry.server, entry.tool))
    }

    pub(in crate::agent) fn receipt(&self, name: &str) -> Option<Value> {
        Some(json!({"name":name,"revision":self.receipts.revision(name)?}))
    }
}

#[cfg(test)]
mod tests;
