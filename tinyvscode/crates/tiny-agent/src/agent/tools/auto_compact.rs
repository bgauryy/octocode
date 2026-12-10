//! Automatic in-turn compaction: when context occupancy crosses `75%` of the model window,
//! when the next request or a tool result would not fit, or when the provider rejects the
//! context size, the turn checkpoints earlier history, prunes old tool output and continues.
//! The client sees `_tinyeditor/compaction` (`in_progress` → `completed`/`failed`) meanwhile.

use std::sync::Mutex;

use anyhow::Result;
use serde_json::{Value, json};

use super::{MAX_CONTEXT_BYTES, Request, State, ToolScope, replay, transport};
use crate::direct::{Wire, compact, envelope};
mod scrub;
use scrub::scrub_row_tool_payload;

const AUTO_COMPACT_BYTES: usize = 768 * 1024;
/// After compacting, a turn compacts again on the threshold only once its body grew this much,
/// so a checkpoint that cannot get under the threshold never repeats every round.
const REARM_BYTES: usize = 64 * 1024;
/// A request body above this compacts before it is sent (the encoded request adds framing).
const SEND_LIMIT_BYTES: usize = MAX_CONTEXT_BYTES - MAX_CONTEXT_BYTES / 8;
const KEEP_RECENT_ROWS: usize = 6;
const PRUNE_MIN_TEXT_BYTES: usize = 512;
const PRUNED_RECEIPT: &str =
    "[Auto-compacted earlier tool output; re-read exact path:line if needed]";

/// Token context window for automatic `75%` compaction gating: the input-token limit the
/// provider's model catalog states, else a conservative default.
#[must_use]
pub(super) fn model_context_window(request: &Request, state: &Mutex<State>) -> u64 {
    if let Some(limit) = crate::agent::providers::discover::input_token_limit(request, state) {
        return limit;
    }
    let lower = request.model.to_ascii_lowercase();
    if lower.contains("1m") || matches!(request.wire, Wire::GeminiGenerateContent) {
        1_000_000
    } else {
        200_000
    }
}

#[derive(Default)]
pub(super) struct ContextGate {
    pub warned_pressure: bool,
    compacted_at: Option<usize>,
}

impl ContextGate {
    fn armed(&self, bytes: usize) -> bool {
        self.compacted_at
            .is_none_or(|at| bytes >= at.saturating_add(REARM_BYTES))
    }
}

/// The live turn state compaction rewrites: the request body and its checkpoint prefix.
pub(super) struct Live<'a> {
    pub prefix: &'a mut compact::Prefix,
    pub body: &'a mut Value,
    pub gate: &'a mut ContextGate,
}

/// Compacts between rounds once occupancy exceeds `75%` of the model window (tokens reported by
/// the last request) or the automatic byte threshold.
pub(super) fn maybe_auto_compact(
    scope: &mut ToolScope,
    request: &Request,
    live: &mut Live<'_>,
    state: &Mutex<State>,
    last_input_tokens: Option<u64>,
) -> bool {
    let over_tokens =
        last_input_tokens.is_some_and(|t| t >= (model_context_window(request, state) * 3) / 4);
    let bytes = live.body.to_string().len();
    if !(over_tokens || bytes >= AUTO_COMPACT_BYTES) || !live.gate.armed(bytes) {
        return false;
    }
    compact_turn(scope, request, live, state, compact::Reason::Threshold)
}

/// Sends the next round, compacting first when the body would not fit and once more when the
/// provider rejects the context size, so pressure never ends the turn by itself.
pub(super) fn send_round(
    scope: &mut ToolScope,
    request: &Request,
    live: &mut Live<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    if live.body.to_string().len() > SEND_LIMIT_BYTES {
        compact_turn(scope, request, live, state, compact::Reason::Overflow);
    }
    match replay::send(scope, request, live, state) {
        Err(err)
            if transport::is_context_overflow(&err)
                && compact_turn(scope, request, live, state, compact::Reason::Overflow) =>
        {
            replay::send(scope, request, live, state)
        }
        other => other,
    }
}

/// Checkpoints earlier turns through the session (journaled), prunes old in-turn tool output and
/// tells the model what happened. Returns whether the body shrank.
pub(super) fn compact_turn(
    scope: &mut ToolScope,
    request: &Request,
    live: &mut Live<'_>,
    state: &Mutex<State>,
    reason: compact::Reason,
) -> bool {
    let before = live.body.to_string().len();
    let _ = (scope.update)(compact::status(reason, "in_progress", None));
    let summary = compact::auto_summary(&request.messages, request.secret.as_deref());
    let mut changed = false;
    if let Ok(res) = (scope.host_request)(compact::METHOD, json!({ "summary": summary }), state)
        && res["compacted"] == true
    {
        live.prefix.apply(request.wire, live.body, &summary);
        changed = true;
    }
    if let Some(first) = prune_old_in_turn_tool_outputs(request.wire, live.body) {
        live.prefix.edited(request.wire, live.body, first);
        changed = true;
    }
    let mut after = live.body.to_string().len();
    changed &= after < before;
    if changed {
        let notice = envelope::wrap_system_notice(
            "harness:auto_compact",
            &format!(
                "Context was auto-checkpointed ({before} -> {after} bytes): earlier history and old tool outputs were summarized. Continue the task; re-read exact `path:line` before editing."
            ),
        );
        let row = if matches!(request.wire, Wire::GeminiGenerateContent) {
            json!({ "role": "user", "parts": [{ "text": notice }] })
        } else {
            json!({ "role": "user", "content": notice })
        };
        if let Some(rows) = live.body[request.wire.rows_key()].as_array_mut() {
            rows.push(row);
        }
        after = live.body.to_string().len();
    }
    live.gate.compacted_at = Some(after);
    let outcome = if changed { "completed" } else { "failed" };
    let _ = (scope.update)(compact::status(reason, outcome, Some((before, after))));
    changed
}

/// Replaces oversized tool-result strings in older rounds while keeping the initial prefix and the
/// latest `KEEP_RECENT_ROWS` rows intact and preserving every `tool_call_id` / `tool_use_id`.
/// Returns the first row it changed: the replayed thinking after it is no longer valid.
pub(super) fn prune_old_in_turn_tool_outputs(wire: Wire, body: &mut Value) -> Option<usize> {
    let rows = body[wire.rows_key()].as_array_mut()?;
    let head_skip = 2usize.min(rows.len());
    let cutoff = rows.len().saturating_sub(KEEP_RECENT_ROWS);
    if cutoff <= head_skip {
        return None;
    }
    let mut first = None;
    for (at, row) in rows.iter_mut().enumerate().take(cutoff).skip(head_skip) {
        if scrub_row_tool_payload(wire, row) {
            first = first.or(Some(at));
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Message;
    use std::sync::Arc;

    fn fixture(wire: Wire, base_url: String) -> (Request, Value) {
        let req = Request {
            options: crate::direct::TurnOptions::default(),
            wire,
            base_url,
            model: "claude-sonnet-4-6".into(),
            secret: Some("TOP_SECRET_123".into()),
            messages: vec![
                Message::User("Old task TOP_SECRET_123".into()),
                Message::Assistant("Old answer".into()),
                Message::User("Current big task".into()),
            ],
        };
        let mut body = wire.body(&req.model, &req.messages);
        for i in 0..5 {
            let rows = body[wire.rows_key()].as_array_mut().unwrap();
            rows.push(json!({"role": "assistant", "content": [{"type": "tool_use", "id": format!("t{i}"), "name": "read", "input": {}}]}));
            rows.push(json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": format!("t{i}"), "content": "x".repeat(2_048)}]}));
        }
        (req, body)
    }

    fn scope(updates: Arc<Mutex<Vec<Value>>>) -> ToolScope {
        ToolScope {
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
            update: Box::new(move |u| {
                updates.lock().unwrap().push(u);
                Ok(())
            }),
        }
    }

    #[test]
    fn threshold_compacts_without_a_prior_warning_reports_status_and_rearms_only_after_growth() {
        let wire = Wire::AnthropicMessages {
            adaptive_thinking: false,
        };
        let (req, mut body) = fixture(wire, "https://api.anthropic.com/v1".into());
        let mut prefix = compact::Prefix::new(wire, &body);
        let updates = Arc::new(Mutex::new(Vec::new()));
        let mut scope = scope(Arc::clone(&updates));
        let state = Mutex::new(State::default());
        let mut gate = ContextGate::default();
        let before_len = body.to_string().len();
        let mut live = Live {
            prefix: &mut prefix,
            body: &mut body,
            gate: &mut gate,
        };
        // 160k >= 150k (75% of 200k): compacts on the first crossing, no warning round needed.
        assert!(maybe_auto_compact(
            &mut scope,
            &req,
            &mut live,
            &state,
            Some(160_000)
        ));
        assert!(live.body.to_string().len() < before_len);
        assert!(live.body.to_string().contains("harness:auto_compact"));
        // The same pressure right after does not compact again until the body grows.
        assert!(!maybe_auto_compact(
            &mut scope,
            &req,
            &mut live,
            &state,
            Some(160_000)
        ));
        let seen = updates.lock().unwrap();
        let statuses: Vec<_> = seen
            .iter()
            .filter(|u| u["sessionUpdate"] == compact::STATUS_UPDATE)
            .map(|u| (u["status"].as_str().unwrap(), u["reason"].as_str().unwrap()))
            .collect();
        assert_eq!(
            statuses,
            [("in_progress", "threshold"), ("completed", "threshold")]
        );
        assert!(seen[1]["afterBytes"].as_u64() < seen[1]["beforeBytes"].as_u64());
    }

    #[test]
    fn provider_context_overflow_compacts_and_retries_the_same_round() {
        use std::io::{BufRead, BufReader, Read, Write};
        let wire = Wire::AnthropicMessages {
            adaptive_thinking: false,
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut sizes = Vec::new();
            for (status, reply) in [
                (
                    "400 Bad Request",
                    json!({"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}),
                ),
                (
                    "200 OK",
                    json!({"content":[{"type":"text","text":"fits now"}],"stop_reason":"end_turn"}),
                ),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut payload = vec![0; length];
                reader.read_exact(&mut payload).unwrap();
                sizes.push(length);
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{reply}"
                )
                .unwrap();
            }
            sizes
        });
        let (req, mut body) = fixture(wire, base);
        let mut prefix = compact::Prefix::new(wire, &body);
        let updates = Arc::new(Mutex::new(Vec::new()));
        let mut scope = scope(Arc::clone(&updates));
        let state = Mutex::new(State::default());
        let mut gate = ContextGate::default();
        let mut live = Live {
            prefix: &mut prefix,
            body: &mut body,
            gate: &mut gate,
        };
        let reply = send_round(&mut scope, &req, &mut live, &state).unwrap();
        assert_eq!(wire.decode(&reply).unwrap(), "fits now");
        let sizes = server.join().unwrap();
        assert!(sizes[1] < sizes[0], "retry must send the compacted body");
        assert!(
            updates
                .lock()
                .unwrap()
                .iter()
                .any(|u| u["status"] == "completed" && u["reason"] == "overflow")
        );
    }

    #[test]
    fn the_window_is_the_stated_input_limit_and_a_default_only_when_unstated() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1beta", socket.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = socket.accept().unwrap();
            std::io::Read::read(&mut stream, &mut [0; 4096]).unwrap();
            let reply = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"inputTokenLimit\":32768}";
            std::io::Write::write_all(&mut stream, reply.as_bytes()).unwrap();
        });
        let (mut req, _) = fixture(Wire::GeminiGenerateContent, base);
        req.model = "gemma".into();
        assert_eq!(model_context_window(&req, &Mutex::default()), 32_768);
        server.join().unwrap();
        req.wire = Wire::OpenAiChat;
        req.model = "unlisted".into();
        assert_eq!(model_context_window(&req, &Mutex::default()), 200_000);
    }
}
