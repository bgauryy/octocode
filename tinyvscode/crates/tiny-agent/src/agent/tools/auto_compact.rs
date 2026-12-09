//! Automatic server-side compaction fallback triggered when context occupancy exceeds `75%`
//! of the model's context window on a round *after* `harness:context_budget` has warned.

use std::sync::Mutex;

use serde_json::{Value, json};

use super::{Request, State, ToolScope, redact};
use crate::direct::{Message, Wire, compact, envelope, plan};

const AUTO_COMPACT_BYTES: usize = 768 * 1024;
const KEEP_RECENT_ROWS: usize = 6;
const PRUNE_MIN_TEXT_BYTES: usize = 512;
const PRUNED_RECEIPT: &str = "[Auto-compacted earlier tool output (>=75% context window); re-read exact path:line if needed]";

/// Conservative token context window for automatic `75%` compaction gating.
#[must_use]
pub(super) fn model_context_window(wire: Wire, model: &str) -> u64 {
    let lower = model.to_ascii_lowercase();
    if lower.contains("1m") || matches!(wire, Wire::GeminiGenerateContent) {
        1_000_000
    } else {
        200_000
    }
}

#[derive(Default)]
pub(super) struct ContextGate {
    pub warned_pressure: bool,
    pub auto_compacted: bool,
}

/// Runs automatic checkpoint + old-round tool-output pruning if `gate.warned_pressure` was already
/// set on an earlier round and occupancy now exceeds `75%` of the model's context window.
pub(super) fn maybe_auto_compact(
    scope: &mut ToolScope,
    request: &Request,
    prefix: &mut compact::Prefix,
    body: &mut Value,
    state: &Mutex<State>,
    last_input_tokens: Option<u64>,
    gate: &mut ContextGate,
) -> bool {
    if !gate.warned_pressure || gate.auto_compacted {
        return false;
    }
    let window = model_context_window(request.wire, &request.model);
    let token_threshold = (window * 3) / 4;
    let over_tokens = last_input_tokens.is_some_and(|t| t >= token_threshold);
    let before_bytes = body.to_string().len();
    let over_bytes = before_bytes >= AUTO_COMPACT_BYTES;
    if !over_tokens && !over_bytes {
        return false;
    }

    let summary = synthesize_checkpoint_summary(request);
    let mut changed = false;
    if let Ok(res) = (scope.host_request)(compact::METHOD, json!({ "summary": summary }), state)
        && res["compacted"] == true
    {
        prefix.apply(request.wire, body, &summary);
        changed = true;
    }

    if over_tokens || body.to_string().len() >= AUTO_COMPACT_BYTES || !changed {
        changed |= prune_old_in_turn_tool_outputs(request.wire, body);
    }

    if changed {
        gate.auto_compacted = true;
        let after_bytes = body.to_string().len();
        let notice = envelope::wrap_system_notice(
            "harness:auto_compact",
            &format!(
                "Context exceeded 75% capacity ({before_bytes} -> {after_bytes} bytes); earlier history/tool outputs were auto-checkpointed. Re-read exact `path:line` before editing."
            ),
        );
        let row = if matches!(request.wire, Wire::GeminiGenerateContent) {
            json!({ "role": "user", "parts": [{ "text": notice }] })
        } else {
            json!({ "role": "user", "content": notice })
        };
        if let Some(rows) = body[request.wire.rows_key()].as_array_mut() {
            rows.push(row);
        }
    }
    changed
}

fn synthesize_checkpoint_summary(request: &Request) -> String {
    let mut parts = Vec::new();
    if let Some(first_user) = request.messages.iter().find_map(|m| match m {
        Message::User(t) | Message::UserMedia { text: t, .. } if !t.trim().is_empty() => {
            Some(snippet(t, 480))
        }
        _ => None,
    }) {
        parts.push(format!("Initial goal: {first_user}"));
    }
    if let Some(latest_user) = request.messages.iter().rev().find_map(|m| match m {
        Message::User(t) | Message::UserMedia { text: t, .. } if !t.trim().is_empty() => {
            Some(snippet(t, 480))
        }
        _ => None,
    }) && parts.first().is_none_or(|p| !p.ends_with(&latest_user))
    {
        parts.push(format!("Current request: {latest_user}"));
    }
    let notes: Vec<String> = request
        .messages
        .iter()
        .rev()
        .filter_map(|m| match m {
            Message::Assistant(t) if !t.trim().is_empty() => Some(snippet(t, 360)),
            _ => None,
        })
        .take(2)
        .collect();
    if !notes.is_empty() {
        parts.push(format!("Recent findings: {}", notes.join(" | ")));
    }
    if let Some(plan_note) = plan::unfinished_summary(&request.messages) {
        parts.push(plan_note);
    }
    if parts.is_empty() {
        parts.push("Auto-checkpoint of earlier conversation turns.".to_owned());
    }
    redact(&parts.join("\n"), request.secret.as_deref())
}

fn snippet(text: &str, max_bytes: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let end = trimmed.floor_char_boundary(max_bytes);
    format!("{}...", &trimmed[..end])
}

/// Replaces oversized tool-result strings in older rounds while keeping the initial prefix and the
/// latest `KEEP_RECENT_ROWS` rows intact and preserving every `tool_call_id` / `tool_use_id`.
pub(super) fn prune_old_in_turn_tool_outputs(wire: Wire, body: &mut Value) -> bool {
    let Some(rows) = body[wire.rows_key()].as_array_mut() else {
        return false;
    };
    let head_skip = 2usize.min(rows.len());
    let cutoff = rows.len().saturating_sub(KEEP_RECENT_ROWS);
    if cutoff <= head_skip {
        return false;
    }
    let mut pruned = false;
    for row in &mut rows[head_skip..cutoff] {
        pruned |= scrub_row_tool_payload(wire, row);
    }
    pruned
}

fn scrub_row_tool_payload(wire: Wire, row: &mut Value) -> bool {
    let mut changed = false;
    match wire {
        Wire::OpenAiChat if row["role"] == "tool" => {
            if row["content"]
                .as_str()
                .is_some_and(|s| s.len() > PRUNE_MIN_TEXT_BYTES)
            {
                row["content"] = json!(PRUNED_RECEIPT);
                changed = true;
            }
        }
        Wire::AnthropicMessages { .. } if row["role"] == "user" => {
            if let Some(blocks) = row["content"].as_array_mut() {
                for b in blocks {
                    if b["type"] == "tool_result" {
                        let big = b["content"]
                            .as_str()
                            .is_some_and(|s| s.len() > PRUNE_MIN_TEXT_BYTES)
                            || (b["content"].is_array()
                                && b["content"].to_string().len() > PRUNE_MIN_TEXT_BYTES);
                        if big {
                            b["content"] = json!(PRUNED_RECEIPT);
                            changed = true;
                        }
                    }
                }
            }
        }
        Wire::GeminiGenerateContent if row["role"] == "user" => {
            if let Some(parts) = row["parts"].as_array_mut() {
                for p in parts {
                    if p.get("functionResponse").is_some()
                        && p["functionResponse"]["response"].to_string().len()
                            > PRUNE_MIN_TEXT_BYTES
                    {
                        p["functionResponse"]["response"] =
                            json!({ "content": [{ "type": "text", "text": PRUNED_RECEIPT }] });
                        changed = true;
                    }
                }
            }
        }
        _ => {}
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn auto_compact_waits_for_prior_warning_then_checkpoints_and_prunes_old_tool_rows() {
        let wire = Wire::AnthropicMessages {
            adaptive_thinking: false,
        };
        let req = Request {
            options: crate::direct::TurnOptions::default(),
            wire,
            base_url: "https://api.anthropic.com/v1".into(),
            model: "claude-sonnet-4-6".into(),
            secret: Some("TOP_SECRET_123".into()),
            messages: vec![
                Message::User("Old task TOP_SECRET_123".into()),
                Message::Assistant("Old answer".into()),
                Message::User("Current big task".into()),
            ],
        };
        let mut body = wire.body(&req.model, &req.messages);
        let mut prefix = compact::Prefix::new(wire, &body);
        for i in 0..5 {
            let rows = body["messages"].as_array_mut().unwrap();
            rows.push(json!({"role": "assistant", "content": [{"type": "tool_use", "id": format!("t{i}"), "name": "read", "input": {}}]}));
            rows.push(json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": format!("t{i}"), "content": "x".repeat(2_048)}]}));
        }
        let state = Mutex::new(State::default());
        let mut scope = ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: "/tmp".into(),
            socket: None,
            external: vec![],
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|method, p, _| {
                assert_eq!(method, compact::METHOD);
                assert!(!p["summary"].as_str().unwrap().contains("TOP_SECRET_123"));
                Ok(json!({ "compacted": true }))
            }),
            update: Box::new(|_| Ok(())),
        };
        let mut gate = ContextGate::default();
        // Not warned yet -> does NOT fire even at 160k tokens!
        assert!(!maybe_auto_compact(
            &mut scope,
            &req,
            &mut prefix,
            &mut body,
            &state,
            Some(160_000),
            &mut gate
        ));
        gate.warned_pressure = true;
        // After warning, 160k >= 150k (75% of 200k) -> checkpoints AND prunes old tool_result rows!
        let before_len = body.to_string().len();
        assert!(maybe_auto_compact(
            &mut scope,
            &req,
            &mut prefix,
            &mut body,
            &state,
            Some(160_000),
            &mut gate
        ));
        assert!(gate.auto_compacted && body.to_string().len() < before_len);
        assert!(body.to_string().contains("harness:auto_compact"));
    }
}
