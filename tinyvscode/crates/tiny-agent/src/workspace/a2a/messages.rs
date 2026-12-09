//! Correlated A2A messaging (`send`, `inbox`, `reply`, and between-round `drain_undelivered`).

use anyhow::{Context, Result, ensure};
use redb::ReadableTable;
use serde_json::{Value, json};

use super::{
    A2AHub, A2AMessage, MAX_SUMMARY_CHARS, MESSAGES, META, MSG_TTL_SECS, MessageKind, PeerContext,
    ReplyOutcome, now_secs,
    store::{find_idempotent, prune_messages, push_unique},
};
use crate::memory::looks_like_secret;

impl A2AHub {
    pub(super) fn exec_send(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        let _ = self.touch_peer(peer, None, None, None);
        let to = args["to"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("`send` requires non-empty `to` (peer id or \"*\")")?;
        ensure!(to != peer.id, "Cannot send an A2A message to yourself");
        let kind: MessageKind = serde_json::from_value(
            args.get("kind")
                .cloned()
                .unwrap_or_else(|| json!("finding")),
        )
        .context("Invalid message `kind`")?;
        ensure!(
            kind != MessageKind::Reply,
            "Use `action: \"reply\"` with `replyTo` to answer a message"
        );
        let summary = clean_checked_text(
            args["summary"]
                .as_str()
                .context("`send` requires `summary`")?,
            "summary",
            MAX_SUMMARY_CHARS,
            peer.secret,
        )?;
        let plan = opt_checked_text(args.get("plan"), "plan", MAX_SUMMARY_CHARS, peer.secret)?;
        let goals = opt_checked_text(args.get("goals"), "goals", MAX_SUMMARY_CHARS, peer.secret)?;
        let kpis = checked_list(args.get("kpis"), "kpis", 12, peer.secret)?;
        let references = checked_list(args.get("references"), "references", 16, peer.secret)?;
        if kind == MessageKind::Request {
            ensure!(
                goals.is_some() && !kpis.is_empty(),
                "A2A `request` delegation requires explicit `goals` and at least 1 measurable entry in `kpis` (plus `plan` and `path:line` `references`)"
            );
        }
        let key = opt_checked_text(args.get("key"), "key", 160, peer.secret)?;
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let msg;
        {
            let mut meta = txn.open_table(META)?;
            let mut msgs = txn.open_table(MESSAGES)?;
            prune_messages(&mut msgs, now)?;
            if let Some(k) = key.as_deref()
                && let Some(existing) = find_idempotent(&msgs, peer.id, k)?
            {
                return Ok(
                    json!({ "sent": true, "deduplicated": true, "message": existing.public_json() }),
                );
            }
            let seq = meta.get("seq")?.map_or(0, |v| v.value()) + 1;
            meta.insert("seq", seq)?;
            let context_id =
                opt_checked_text(args.get("contextId"), "contextId", 128, peer.secret)?
                    .unwrap_or_else(|| format!("ctx-{seq}"));
            let task_id = opt_checked_text(args.get("taskId"), "taskId", 128, peer.secret)?;
            let reply_required = args
                .get("replyRequired")
                .and_then(Value::as_bool)
                .unwrap_or(kind == MessageKind::Request);
            msg = A2AMessage {
                id: seq,
                context_id,
                task_id,
                from: peer.id.to_owned(),
                to: to.to_owned(),
                kind,
                summary,
                plan,
                goals,
                kpis,
                references,
                reply_required,
                reply_to: None,
                outcome: None,
                key,
                acked_by: Vec::new(),
                delivered_to: Vec::new(),
                created_at: now,
            };
            msgs.insert(seq, serde_json::to_vec(&msg)?.as_slice())?;
        }
        txn.commit()?;
        Ok(json!({ "sent": true, "message": msg.public_json() }))
    }

    pub(super) fn exec_inbox(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        let _ = self.touch_peer(peer, None, None, None);
        let after = args.get("after").and_then(Value::as_u64).unwrap_or(0);
        let ack = args.get("ack").and_then(Value::as_bool).unwrap_or(false);
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let mut items = Vec::new();
        {
            let mut table = txn.open_table(MESSAGES)?;
            prune_messages(&mut table, now)?;
            let mut updates = Vec::new();
            for row in table.range((after + 1)..)? {
                let (k, v) = row?;
                let Ok(mut m) = serde_json::from_slice::<A2AMessage>(v.value()) else {
                    continue;
                };
                if !m.is_unread_for(peer.id) {
                    continue;
                }
                let mut mutated = push_unique(&mut m.delivered_to, peer.id);
                if ack && !m.reply_required {
                    mutated |= push_unique(&mut m.acked_by, peer.id);
                }
                items.push(m.public_json());
                if mutated {
                    updates.push((k.value(), serde_json::to_vec(&m)?));
                }
            }
            for (id, bytes) in updates {
                table.insert(id, bytes.as_slice())?;
            }
        }
        txn.commit()?;
        Ok(json!({ "messages": items, "count": items.len() }))
    }

    pub(super) fn exec_reply(&self, peer: &PeerContext<'_>, args: &Value) -> Result<Value> {
        let _ = self.touch_peer(peer, None, None, None);
        let reply_to = args["replyTo"]
            .as_u64()
            .context("`reply` requires integer `replyTo`")?;
        let outcome: ReplyOutcome = serde_json::from_value(args["outcome"].clone())
            .context("`reply` requires valid `outcome`")?;
        let summary = clean_checked_text(
            args["summary"]
                .as_str()
                .context("`reply` requires `summary`")?,
            "summary",
            MAX_SUMMARY_CHARS,
            peer.secret,
        )?;
        let kpis = checked_list(args.get("kpis"), "kpis", 12, peer.secret)?;
        let references = checked_list(args.get("references"), "references", 16, peer.secret)?;
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let reply_msg;
        {
            let mut meta = txn.open_table(META)?;
            let mut msgs = txn.open_table(MESSAGES)?;
            let mut parent: A2AMessage = msgs
                .get(reply_to)?
                .and_then(|g| serde_json::from_slice(g.value()).ok())
                .with_context(|| format!("Unknown message `{reply_to}`"))?;
            let _ = push_unique(&mut parent.acked_by, peer.id);
            let _ = push_unique(&mut parent.delivered_to, peer.id);
            msgs.insert(reply_to, serde_json::to_vec(&parent)?.as_slice())?;

            let seq = meta.get("seq")?.map_or(0, |v| v.value()) + 1;
            meta.insert("seq", seq)?;
            reply_msg = A2AMessage {
                id: seq,
                context_id: parent.context_id,
                task_id: parent.task_id,
                from: peer.id.to_owned(),
                to: parent.from,
                kind: MessageKind::Reply,
                summary,
                plan: None,
                goals: None,
                kpis,
                references,
                reply_required: false,
                reply_to: Some(reply_to),
                outcome: Some(outcome),
                key: Some(format!("reply:{reply_to}:{}", peer.id)),
                acked_by: Vec::new(),
                delivered_to: Vec::new(),
                created_at: now,
            };
            msgs.insert(seq, serde_json::to_vec(&reply_msg)?.as_slice())?;
        }
        txn.commit()?;
        Ok(json!({ "replied": true, "message": reply_msg.public_json() }))
    }

    pub fn drain_undelivered(&self, peer_id: &str) -> Result<Vec<Value>> {
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let mut fresh = Vec::new();
        {
            let mut table = txn.open_table(MESSAGES)?;
            let mut updates = Vec::new();
            for row in table.iter()? {
                let (k, v) = row?;
                let Ok(mut m) = serde_json::from_slice::<A2AMessage>(v.value()) else {
                    continue;
                };
                if now.saturating_sub(m.created_at) <= MSG_TTL_SECS
                    && m.is_unread_for(peer_id)
                    && push_unique(&mut m.delivered_to, peer_id)
                {
                    fresh.push(m.public_json());
                    updates.push((k.value(), serde_json::to_vec(&m)?));
                }
            }
            for (id, bytes) in updates {
                table.insert(id, bytes.as_slice())?;
            }
        }
        txn.commit()?;
        Ok(fresh)
    }
}

pub(super) fn extract_strings(raw: Option<&Value>) -> Vec<String> {
    raw.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect()
}

fn clean_checked_text(
    raw: &str,
    field: &str,
    max_chars: usize,
    secret: Option<&str>,
) -> Result<String> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.chars().count() <= max_chars,
        "`{field}` must be 1..={max_chars} characters"
    );
    ensure!(
        !looks_like_secret(trimmed, secret),
        "Refusing to store secrets in `{field}`"
    );
    Ok(trimmed.to_owned())
}

fn opt_checked_text(
    raw: Option<&Value>,
    field: &str,
    max_chars: usize,
    secret: Option<&str>,
) -> Result<Option<String>> {
    raw.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_checked_text(s, field, max_chars, secret))
        .transpose()
}

fn checked_list(
    raw: Option<&Value>,
    field: &str,
    max_items: usize,
    secret: Option<&str>,
) -> Result<Vec<String>> {
    let list = extract_strings(raw);
    ensure!(
        list.len() <= max_items,
        "`{field}` accepts at most {max_items} entries"
    );
    for item in &list {
        ensure!(
            item.chars().count() <= 320 && !looks_like_secret(item, secret),
            "Invalid or secret entry in `{field}`"
        );
    }
    Ok(list)
}
