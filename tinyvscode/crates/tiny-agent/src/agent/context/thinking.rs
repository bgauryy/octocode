//! Preserved thinking on the Anthropic Messages wire.
//!
//! A Claude thinking block's `signature` binds everything sent before it (`system`, `tools`, every
//! earlier message and the thinking block before it). Replaying a block after any of that changed
//! fails the API's history check (HTTP 400, "bound to a different conversation"). The harness
//! keeps history append-only and replays every block unchanged; where it must edit rows it
//! already sent (a checkpoint splice, pruned tool output, a checkpoint's verbatim tail), it removes
//! the thinking blocks after the edit point: removing a trailing run keeps every earlier block
//! valid. Only Anthropic rows carry these blocks: Gemini `thoughtSignature` parts and `OpenAI`
//! rows are never touched.
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{State, Wire};

/// Stands in for an assistant turn that held only thinking, since an empty turn is invalid.
const EMPTY_TURN: &str = "(reasoning omitted)";
/// The retry notice's reason when a refused replay is sent again without the refused blocks.
pub(in crate::agent) const REPLAY_DROPPED: &str = "thinking_replay";

/// Whether this wire binds thinking blocks to the conversation that produced them.
pub(in crate::agent) const fn binds(wire: Wire) -> bool {
    matches!(wire, Wire::AnthropicMessages { .. })
}

fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

/// Removes the thinking blocks of one assistant row from content index `from` on.
pub(in crate::agent) fn strip_row(row: &mut Value, from: usize) -> bool {
    if row["role"] != "assistant" {
        return false;
    }
    // `get_mut`, not `IndexMut`, which would add a `content: null` to a row that has none.
    let Some(blocks) = row.get_mut("content").and_then(Value::as_array_mut) else {
        return false;
    };
    let before = blocks.len();
    let mut index = 0;
    blocks.retain(|block| {
        let keep = index < from || !is_thinking(block);
        index += 1;
        keep
    });
    let removed = blocks.len() != before;
    if removed && blocks.is_empty() {
        blocks.push(json!({"type": "text", "text": EMPTY_TURN}));
    }
    removed
}

/// Removes every thinking block in `rows[from..]`.
pub(in crate::agent) fn drop_from(rows: &mut [Value], from: usize) -> bool {
    rows.iter_mut()
        .skip(from)
        .fold(false, |removed, row| strip_row(row, 0) | removed)
}

/// After the live request body was edited at row `from`: drops the thinking replayed after it.
pub(in crate::agent) fn drop_after_edit(wire: Wire, body: &mut Value, from: usize) -> bool {
    binds(wire)
        && body
            .get_mut(wire.rows_key())
            .and_then(Value::as_array_mut)
            .is_some_and(|rows| drop_from(rows, from))
}

/// The same row without thinking when `stale`, on a wire that binds thinking.
pub(in crate::agent) fn without_if(wire: Wire, mut row: Value, stale: bool) -> Value {
    if stale && binds(wire) {
        strip_row(&mut row, 0);
    }
    row
}

/// The API refused a replayed thinking block: the history check (`bound to a different
/// conversation`) or a signature it cannot verify.
fn refused_replay(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("http 400")
        && lower.contains("thinking")
        && (lower.contains("bound to a different conversation")
            || lower.contains("invalid `signature`")
            || lower.contains("invalid signature"))
}

fn leading_number(text: &str) -> Option<(usize, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    Some((text[..digits].parse().ok()?, &text[digits..]))
}

/// The `messages.N.content.M` block a refusal names.
fn named_block(text: &str) -> Option<(usize, usize)> {
    text.match_indices("messages.").find_map(|(at, key)| {
        let (message, rest) = leading_number(&text[at + key.len()..])?;
        let (block, _) = leading_number(rest.strip_prefix(".content.")?)?;
        Some((message, block))
    })
}

/// After the API refused a replayed thinking block: removes the named block and every thinking
/// block after it (all of them when the refusal names none), the documented one-time recovery
/// that works with or without a `thinking` parameter and needs no beta header. Returns whether
/// anything was removed, i.e. whether sending the request again can succeed.
pub(in crate::agent) fn drop_refused(wire: Wire, body: &mut Value, error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    if !binds(wire) || !refused_replay(&text) {
        return false;
    }
    let Some(rows) = body.get_mut(wire.rows_key()).and_then(Value::as_array_mut) else {
        return false;
    };
    let named = match named_block(&text) {
        Some((message, block)) if message < rows.len() => {
            strip_row(&mut rows[message], block) | drop_from(rows, message + 1)
        }
        _ => false,
    };
    named || drop_from(rows, 0)
}

/// Tells the client the request is sent once more without the refused reasoning.
pub(in crate::agent) fn announce_dropped(state: &Mutex<State>) {
    let notice = state.lock().expect("turn state mutex").notice.clone();
    if let Some(notice) = notice {
        let _ = notice(json!({
            "sessionUpdate": crate::acp::RETRY_UPDATE, "attempt": 2, "maxAttempts": 2,
            "retryInMs": 0, "reason": REPLAY_DROPPED,
        }));
    }
}

#[cfg(test)]
#[path = "thinking_tests.rs"]
mod tests;
