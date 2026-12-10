//! Durable thinking cuts: what changed between turns, found by comparison, never by a list.
//!
//! A session keeps a digest of its last request ([`Sent`]). The next turn rebuilds its request
//! from the journal and the current workspace (system prompt, tools, workspace notes, MCP hot
//! schemas, history); the first row whose digest differs from the last request, or row `0` when
//! the system prompt or the tool set changed, is where every later thinking block stopped being
//! valid. The turn drops those blocks before it sends anything and asks the session to drop the
//! same blocks from the journal ([`METHOD`]), so later turns replay exactly what was sent and the
//! cut is paid once. A refused replay is cut and journaled the same way.
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

use super::{Wire, thinking};

/// Session request: drop the listed thinking blocks (`blocks`: [`block_id`]s) from the journal.
pub(in crate::agent) const METHOD: &str = "_tinyeditor/session/thinking_cut";

/// What the history check binds, as digests: system prompt and tool set, then each row.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::agent) struct Sent {
    binding: u64,
    rows: Vec<u64>,
}

/// `cache_control` markers may move freely and string content is shorthand for one text block:
/// neither is an edit, so neither changes a digest.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| key.as_str() != "cache_control")
                .map(|(key, value)| match (key.as_str(), value) {
                    ("content", Value::String(text)) => {
                        (key.clone(), json!([{"type": "text", "text": text}]))
                    }
                    _ => (key.clone(), canonical(value)),
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

fn digest(value: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    canonical(value).to_string().hash(&mut hasher);
    hasher.finish()
}

impl Sent {
    /// The digest of a request body on a wire that binds thinking.
    pub(in crate::agent) fn of(wire: Wire, body: &Value) -> Option<Self> {
        if !thinking::binds(wire) {
            return None;
        }
        // The tool set binds, not its order.
        let mut tools: Vec<u64> = body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(digest)
            .collect();
        tools.sort_unstable();
        let mut hasher = DefaultHasher::new();
        (digest(&body["system"]), tools).hash(&mut hasher);
        Some(Self {
            binding: hasher.finish(),
            rows: body[wire.rows_key()]
                .as_array()
                .into_iter()
                .flatten()
                .map(digest)
                .collect(),
        })
    }

    /// The first row of `now` that no longer matches this request; rows past its end are new.
    fn first_change(&self, now: &Self) -> Option<usize> {
        if self.binding != now.binding {
            return Some(0);
        }
        let shared = self.rows.len().min(now.rows.len());
        (0..shared)
            .find(|&at| self.rows[at] != now.rows[at])
            .or((now.rows.len() < self.rows.len()).then_some(shared))
    }
}

/// A thinking block's identity in the journal and in the request alike.
pub(in crate::agent) fn block_id(block: &Value) -> String {
    format!("{:016x}", digest(block))
}

fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

/// The thinking blocks of assistant rows.
pub(in crate::agent) fn ids(rows: &[Value]) -> BTreeSet<String> {
    rows.iter()
        .filter(|row| row["role"] == "assistant")
        .filter_map(|row| row["content"].as_array())
        .flatten()
        .filter(|block| is_thinking(block))
        .map(block_id)
        .collect()
}

/// The thinking blocks in `before` that `after` no longer has.
pub(in crate::agent) fn removed(before: &BTreeSet<String>, after: &[Value]) -> Vec<String> {
    let kept = ids(after);
    before.difference(&kept).cloned().collect()
}

/// Before a turn's first request: drops the thinking replayed after the first row that differs
/// from the session's previous request. Returns the dropped blocks, for the journal.
pub(in crate::agent) fn cut_stale(wire: Wire, body: &mut Value, previous: &Sent) -> Vec<String> {
    let Some(from) = Sent::of(wire, body).and_then(|now| previous.first_change(&now)) else {
        return Vec::new();
    };
    let Some(rows) = body.get_mut(wire.rows_key()).and_then(Value::as_array_mut) else {
        return Vec::new();
    };
    let before = ids(rows);
    thinking::drop_from(rows, from);
    removed(&before, rows)
}

/// Drops the listed blocks from journaled rows the way the request dropped them: a cut removes
/// every thinking block of a row from its first cut block on. Returns the rows changed.
pub(in crate::agent) fn strip_ids(rows: &mut [Value], cut: &BTreeSet<String>) -> usize {
    let mut changed = 0;
    for row in rows.iter_mut() {
        let first = row["content"].as_array().and_then(|blocks| {
            blocks
                .iter()
                .position(|b| is_thinking(b) && cut.contains(&block_id(b)))
        });
        if let Some(at) = first
            && thinking::strip_row(row, at)
        {
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
#[path = "thinking_cut_tests.rs"]
mod tests;
