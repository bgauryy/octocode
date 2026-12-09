//! Runtime execution guardrails: two-tier loop/stagnation detector (`LoopGuard`), reference-first
//! oversized tool-output spilling (`spill_if_oversized`), and proactive context-budget notices.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Catalog, MAX_CONTEXT_BYTES, State, ToolCall, ToolScope, facade};
use crate::direct::{Wire, envelope};
use crate::tools;

const DUPLICATE_READ_LIMIT: usize = 3;
const REPEAT_FAILURE_LIMIT: usize = 3;
pub(super) const MAX_INLINE_TOOL_BYTES: usize = 48 * 1024;
const CONTEXT_PRESSURE_BYTES: usize = 512 * 1024;
const CONTEXT_PRESSURE_TOKENS: u64 = 120_000;
const HEAD_PREVIEW_BYTES: usize = 3_072;
const TAIL_PREVIEW_BYTES: usize = 1_536;

#[derive(Default)]
pub(super) struct LoopGuard {
    read_counts: BTreeMap<(String, String), usize>,
    failure_counts: BTreeMap<(String, String), usize>,
}

impl LoopGuard {
    /// Checks prior to tool execution whether an identical read or identical failing call is looping.
    pub fn check_before(&mut self, call: &ToolCall<'_>, external: &Catalog) -> Option<Value> {
        let key = (call.name.to_owned(), call.args.to_string());
        if let Some(&fails) = self.failure_counts.get(&key)
            && fails + 1 >= REPEAT_FAILURE_LIMIT
        {
            return Some(tools::error_result(
                "Stagnation guard: this exact tool call already failed twice without an intervening state change. Read current state (`search`/`lsp`), pass different arguments, or `ask` the user instead of repeating it.",
            ));
        }
        if facade::is_idempotent_read(call, external) {
            let count = self.read_counts.entry(key).or_insert(0);
            *count += 1;
            if *count >= DUPLICATE_READ_LIMIT {
                return Some(tools::error_result(
                    "Duplicate read-only tool call with identical arguments and no intervening state change. Reuse the evidence already in context, change parameters (`line`/`offset`), or conclude.",
                ));
            }
        }
        None
    }

    /// Updates state after execution: only a *successful* non-read call resets read/failure counters.
    pub fn record_outcome(&mut self, call: &ToolCall<'_>, external: &Catalog, result: &Value) {
        let is_err = result["isError"] == true;
        let key = (call.name.to_owned(), call.args.to_string());
        if is_err {
            *self.failure_counts.entry(key).or_insert(0) += 1;
        } else if !facade::is_idempotent_read(call, external) {
            self.read_counts.clear();
            self.failure_counts.clear();
        }
    }
}

/// Spills oversized (`> 48 KiB`, `<= 2 MiB`) text tool outputs into `.octocode/tmp/tool-outputs/`
/// so model context stays lean while every byte remains reachable via `search(action="read")`.
pub(super) fn spill_if_oversized(
    mut value: Value,
    call_id: &str,
    cwd: &str,
    trusted: bool,
) -> Value {
    let encoded_len = value.to_string().len();
    if encoded_len > MAX_CONTEXT_BYTES / 2 {
        return tools::error_result(
            "Tool output exceeds this turn's context allowance. Narrow the request or use `line`/`limit` or `offset`/`limit` to retrieve pages.",
        );
    }
    if encoded_len <= MAX_INLINE_TOOL_BYTES || !trusted {
        return value;
    }
    let is_bash_output = value.get("output").is_some_and(Value::is_string);
    if !is_bash_output && value["isError"] == true {
        return value;
    }
    let root = Path::new(cwd);
    if !root.is_dir() {
        return value;
    }
    let Some(full_text) = (if is_bash_output {
        value["output"].as_str().map(str::to_owned)
    } else {
        extract_concat_text(&value)
    }) else {
        return value;
    };
    if full_text.len() <= MAX_INLINE_TOOL_BYTES {
        return value;
    }
    let safe_id: String = call_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect();
    let leaf = format!(
        ".octocode/tmp/tool-outputs/{}.txt",
        if safe_id.is_empty() { "out" } else { &safe_id }
    );
    let target = root.join(&leaf);
    let Some(parent) = target.parent() else {
        return value;
    };
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    if builder.create(parent).is_err() || fs::write(&target, full_text.as_bytes()).is_err() {
        return value;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
    }
    let head_end = full_text.floor_char_boundary(HEAD_PREVIEW_BYTES.min(full_text.len()));
    let tail_start =
        full_text.ceil_char_boundary(full_text.len().saturating_sub(TAIL_PREVIEW_BYTES));
    let total_lines = full_text.lines().count().max(1);
    let next_hint = format!(
        "Read exact ranges via search(action=\"read\", path=\"{leaf}\", line=1, limit=120) or search(action=\"search\", path=\"{leaf}\", text=\"...\")."
    );
    if is_bash_output && let Some(obj) = value.as_object_mut() {
        obj.remove("output");
        obj.insert("spilled".to_owned(), json!(true));
        obj.insert("artifactPath".to_owned(), json!(leaf));
        obj.insert("totalBytes".to_owned(), json!(full_text.len()));
        obj.insert("totalLines".to_owned(), json!(total_lines));
        obj.insert("headPreview".to_owned(), json!(&full_text[..head_end]));
        obj.insert("tailPreview".to_owned(), json!(&full_text[tail_start..]));
        obj.insert("next".to_owned(), json!(next_hint));
    } else {
        let summary = json!({
            "spilled": true,
            "artifactPath": leaf,
            "totalBytes": full_text.len(),
            "totalLines": total_lines,
            "headPreview": &full_text[..head_end],
            "tailPreview": &full_text[tail_start..],
            "next": next_hint,
        });
        value["content"] = json!([{ "type": "text", "text": summary.to_string() }]);
    }
    value
}

fn extract_concat_text(value: &Value) -> Option<String> {
    let items = value.get("content")?.as_array()?;
    if items.iter().any(|p| p["type"] == "image") {
        return None;
    }
    let mut out = String::new();
    for part in items {
        if let Some(t) = part["text"].as_str() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(t);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Enforces optional profile-level per-turn request and cumulative input-token circuit breakers.
pub(super) fn check_turn_budget(
    scope: &ToolScope,
    state: &Mutex<State>,
    next_round: usize,
) -> Result<()> {
    let Some(harness) = scope.harness.as_deref() else {
        return Ok(());
    };
    let (spent_reqs, spent_in_tok) = {
        let st = state.lock().expect("turn state mutex");
        (
            st.cache.responses.unwrap_or(0),
            st.cache.input.tokens.unwrap_or(0),
        )
    };
    if let Some(max_req) = harness.max_turn_requests {
        let cap = u64::from(max_req);
        if spent_reqs >= cap || (next_round as u64) >= cap {
            bail!(
                "Turn circuit breaker stopped at {}/{} model requests (`max_turn_requests`)",
                spent_reqs.max(next_round as u64),
                cap
            );
        }
    }
    if let Some(max_tok) = harness.max_turn_input_tokens
        && spent_in_tok >= max_tok
    {
        bail!(
            "Turn circuit breaker stopped at {spent_in_tok}/{max_tok} cumulative input tokens (`max_turn_input_tokens`)"
        );
    }
    Ok(())
}

/// Emits a one-time `<system_notice>` at the tail of `body` when context occupancy crosses soft thresholds.
pub(super) fn maybe_inject_context_pressure(
    scope: &ToolScope,
    wire: Wire,
    body: &mut Value,
    last_input_tokens: Option<u64>,
    warned: &mut bool,
) {
    if *warned {
        return;
    }
    let body_bytes = body.to_string().len();
    let over_bytes = body_bytes >= CONTEXT_PRESSURE_BYTES;
    let over_tokens = last_input_tokens.is_some_and(|t| t >= CONTEXT_PRESSURE_TOKENS);
    if !over_bytes && !over_tokens {
        return;
    }
    *warned = true;
    let _ = &scope.client_name;
    let msg_text = envelope::wrap_system_notice(
        "harness:context_budget",
        &format!(
            "Context occupancy is high ({body_bytes} bytes). At the next clean subtask boundary, call `compact` with goal, constraints, verified `path:line` facts, decisions, and open steps."
        ),
    );
    let row = if matches!(wire, Wire::GeminiGenerateContent) {
        json!({ "role": "user", "parts": [{ "text": msg_text }] })
    } else {
        json!({ "role": "user", "content": msg_text })
    };
    if let Some(rows) = body[wire.rows_key()].as_array_mut() {
        rows.push(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_guard_stops_three_identical_failures_and_resets_only_on_successful_mutation() {
        let mut guard = LoopGuard::default();
        let cat = Catalog::default();
        let bad_edit = ToolCall {
            id: "1",
            name: "edit",
            args: json!({"path": "a.rs", "oldText": "missing", "newText": "ok", "expectedRevision": "1:1"}),
        };
        let err_val = tools::error_result("oldText occurs 0 times");

        assert!(guard.check_before(&bad_edit, &cat).is_none());
        guard.record_outcome(&bad_edit, &cat, &err_val);
        assert!(guard.check_before(&bad_edit, &cat).is_none());
        guard.record_outcome(&bad_edit, &cat, &err_val);
        // 3rd identical failing edit is deterministically blocked!
        let blocked = guard
            .check_before(&bad_edit, &cat)
            .expect("3rd failure blocked");
        assert!(blocked.to_string().contains("Stagnation guard"));

        // A read does NOT reset failure counts, whereas a successful edit DOES!
        let read_call = ToolCall {
            id: "2",
            name: "read",
            args: json!({"path": "a.rs"}),
        };
        guard.record_outcome(
            &read_call,
            &cat,
            &json!({"content": [{"type": "text", "text": "ok"}]}),
        );
        assert!(guard.check_before(&bad_edit, &cat).is_some());

        guard.record_outcome(
            &bad_edit,
            &cat,
            &json!({"content": [{"type": "text", "text": "Saved"}]}),
        );
        assert!(guard.check_before(&bad_edit, &cat).is_none());
    }

    #[test]
    fn oversized_tool_output_spills_losslessly_to_confined_tmp_and_returns_reference() {
        let parent =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-spill-tests");
        fs::create_dir_all(&parent).unwrap();
        let ws = tempfile::tempdir_in(parent).unwrap();
        let big = "line of evidence\n".repeat(4_000); // ~68 KiB > 48 KiB
        let raw = json!({ "content": [{ "type": "text", "text": big }] });

        let out = spill_if_oversized(raw, "call-42", ws.path().to_str().unwrap(), true);
        let parsed: Value =
            serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["spilled"], true);
        let rel = parsed["artifactPath"].as_str().unwrap();
        assert_eq!(fs::read_to_string(ws.path().join(rel)).unwrap(), big);

        // Oversized `bash` (`output` field, including failing builds) also spills while keeping `exitStatus`/`isError`.
        let bash_raw = json!({
            "output": big,
            "truncated": false,
            "exitStatus": { "exitCode": 101 },
            "isError": true
        });
        let bash_out = spill_if_oversized(bash_raw, "bash-99", ws.path().to_str().unwrap(), true);
        assert_eq!(bash_out["spilled"], true);
        assert_eq!(bash_out["isError"], true);
        assert_eq!(bash_out["exitStatus"]["exitCode"], 101);
        assert!(bash_out.get("output").is_none());
        let bash_rel = bash_out["artifactPath"].as_str().unwrap();
        assert_eq!(fs::read_to_string(ws.path().join(bash_rel)).unwrap(), big);
    }

    #[test]
    fn turn_budget_circuit_breaker_enforces_request_and_input_token_caps() {
        use std::sync::Arc;
        let state = Mutex::new(State::default());
        let mut scope = ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: Some(Arc::new(crate::direct::HarnessConfig {
                max_turn_input_tokens: Some(50_000),
                max_turn_requests: Some(3),
                ..crate::direct::HarnessConfig::default()
            })),
            cwd: "/tmp".into(),
            socket: None,
            external: vec![],
            hot_mcp: BTreeMap::new(),
            can_bash: false,
            permissions: Arc::default(),
            host_request: Box::new(|_, _, _| bail!("unused")),
            update: Box::new(|_| Ok(())),
        };
        assert!(check_turn_budget(&scope, &state, 0).is_ok());
        assert!(check_turn_budget(&scope, &state, 2).is_ok());
        assert!(
            check_turn_budget(&scope, &state, 3)
                .unwrap_err()
                .to_string()
                .contains("max_turn_requests")
        );
        {
            let mut st = state.lock().unwrap();
            st.cache.responses = Some(1);
            st.cache.input.tokens = Some(50_000);
        }
        assert!(
            check_turn_budget(&scope, &state, 1)
                .unwrap_err()
                .to_string()
                .contains("max_turn_input_tokens")
        );
        scope.harness = None;
        assert!(check_turn_budget(&scope, &state, 99).is_ok());
    }
}
