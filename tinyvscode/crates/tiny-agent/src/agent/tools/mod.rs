//! Provider function calls over the pinned local editor connector.
use super::{MAX_CONTEXT_BYTES, Request, State, binding, skill_receipt, transport};
use crate::{LocalStream, rpc, tools};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::BufReader, path::PathBuf, sync::Mutex};

pub(in crate::agent) mod a2a_tool;
pub(in crate::agent) mod ask;
mod auto_compact;
pub(in crate::agent) mod codemod;
pub(in crate::agent) mod connector;
mod dispatch;
mod display;
pub(in crate::agent) mod external;
pub(in crate::agent) mod facade;
mod guardrails;
pub(in crate::agent) mod memory_tool;
pub(in crate::agent) mod plan_tool;
pub(in crate::agent) mod swarm_tool;
use auto_compact::{ContextGate, maybe_auto_compact};
use dispatch::execute;
use external::Catalog;
use guardrails::{LoopGuard, check_turn_budget, maybe_inject_context_pressure, spill_if_oversized};
pub(in crate::agent) mod prefix;
mod terminal;
pub(in crate::agent) use terminal::resolve_shell_runner;
use terminal::{bash, cleanup_bg_terminals, effective_action as bash_action, validate_bash_args};
mod extensions;
mod intent;
pub(in crate::agent) use extensions::selected_id;
pub use extensions::{LocalSkill, local_skill_catalog, serve_workspace_skills};
mod selected_skill;
use connector::connector_call;
mod round_history;
use display::contains_secret;

const MAX_MODEL_REQUESTS: usize = 64;

pub(in crate::agent) type HostRequest =
    Box<dyn FnMut(&str, Value, &Mutex<State>) -> Result<Value> + Send>;
pub(in crate::agent) type HostUpdate = Box<dyn FnMut(Value) -> Result<()> + Send>;

pub(in crate::agent) struct ToolScope {
    pub client_name: String,
    pub selected_skill: Option<(String, String)>,
    pub harness: Option<std::sync::Arc<super::HarnessConfig>>,
    pub cwd: String,
    pub socket: Option<PathBuf>,
    pub external: Vec<crate::acp::ExternalMcpServer>,
    pub hot_mcp: std::collections::BTreeMap<String, u64>,
    pub can_bash: bool,
    pub permissions: std::sync::Arc<Mutex<super::permissions::SessionPermissions>>,
    pub host_request: HostRequest,
    pub update: HostUpdate,
}

#[derive(Clone)]
struct ToolCall<'a> {
    id: &'a str,
    name: &'a str,
    args: Value,
}

impl<'a> ToolCall<'a> {
    fn parse(value: &'a Value) -> Result<Self> {
        ensure!(
            value["type"] == "function",
            "Unsupported provider tool call"
        );
        let id = value["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("Missing tool call ID")?;
        let name = value["function"]["name"]
            .as_str()
            .context("Missing function name")?;
        let raw_args = value["function"]["arguments"]
            .as_str()
            .context("Missing function arguments")?;
        let args: Value = if raw_args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(raw_args)
                .map_err(|_| anyhow::anyhow!("Function arguments are not valid JSON"))?
        };
        Ok(Self { id, name, args })
    }
}

pub(in crate::agent) fn run(
    request: &Request,
    mut scope: ToolScope,
    state: &Mutex<State>,
) -> Result<(String, Vec<Value>)> {
    let outcome = run_loop(request, &mut scope, state);
    a2a_tool::set_turn_presence(
        &scope,
        true,
        &request.model,
        crate::a2a::PeerStatus::Available,
    );
    cleanup_bg_terminals(&mut scope, state);
    outcome
}

fn run_loop(
    request: &Request,
    scope: &mut ToolScope,
    state: &Mutex<State>,
) -> Result<(String, Vec<Value>)> {
    let mut connector = None;
    let trusted = connector::trusted_workspace(scope, &mut connector, state)?;
    a2a_tool::set_turn_presence(scope, trusted, &request.model, crate::a2a::PeerStatus::Busy);
    let wire = request.wire;
    let mut external = scope.catalog(trusted, &mut connector, state)?;
    let (mut body, mut prefix) = prefix::body(request, scope, trusted, &external)?;
    selected_skill::activate(
        scope,
        &mut connector,
        &mut external,
        request,
        state,
        &mut body,
        trusted,
    )?;
    register_tools(scope, request, &mut body, trusted);
    let mut used = BTreeSet::new();
    let mut loop_guard = LoopGuard::default();
    let mut ctx_gate = ContextGate::default();
    let mut exchange = Vec::new();
    let writer = state.lock().expect("turn state mutex").round_writer.clone();
    for round in 0..MAX_MODEL_REQUESTS {
        check_turn_budget(scope, state, round)?;
        let reply = transport::send_tool_step(request, &mut body, state)?;
        let Some(batch) = wire.batch(&reply, round)? else {
            if matches!(wire, crate::direct::Wire::AnthropicMessages { .. })
                && reply["stop_reason"] == "pause_turn"
                && round + 1 < MAX_MODEL_REQUESTS
            {
                if let Some(rows) = body[wire.rows_key()].as_array_mut() {
                    rows.push(json!({ "role": "assistant", "content": reply["content"] }));
                }
                continue;
            }
            let text = wire.decode(&reply)?;
            return Ok((redact(&text, request.secret.as_deref()), exchange));
        };
        ensure!(
            round + 1 < MAX_MODEL_REQUESTS,
            "The turn reached its model request limit"
        );
        check_turn_budget(scope, state, round + 1)?;
        let secret = request.secret.as_deref();
        ensure!(
            !contains_secret(&batch.assistant, secret),
            "Provider tool message contained a credential"
        );
        let prepared = prepare_calls(&batch.calls, secret, &mut used)?;
        let commentary = wire.public_text(&reply);
        if !commentary.is_empty() {
            (scope.update)(
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":commentary}}),
            )?;
        }
        let results = execute_batch(
            scope,
            &mut connector,
            &mut external,
            &mut prefix,
            &mut loop_guard,
            &mut body,
            &batch,
            prepared,
            request,
            state,
            writer.as_ref(),
            trusted,
        )?;
        round_history::finish(
            wire,
            &mut body,
            batch.assistant,
            results,
            &external,
            writer.is_none().then_some(&mut exchange),
        );
        a2a_tool::inject_between_round_inbox(scope, trusted, wire, &mut body);
        let round_in = reply["usage"]["input_tokens"]
            .as_u64()
            .or_else(|| reply["usage"]["prompt_tokens"].as_u64());
        let _ = maybe_auto_compact(
            scope,
            request,
            &mut prefix,
            &mut body,
            state,
            round_in,
            &mut ctx_gate,
        );
        maybe_inject_context_pressure(
            scope,
            wire,
            &mut body,
            round_in,
            &mut ctx_gate.warned_pressure,
        );
    }
    bail!("The turn reached its model request limit")
}

#[expect(
    clippy::too_many_arguments,
    reason = "executes one validated tool batch against live turn state, prefix checkpoint, and journal writer"
)]
fn execute_batch(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    prefix: &mut super::compact::Prefix,
    loop_guard: &mut LoopGuard,
    body: &mut Value,
    batch: &super::tool_wire::Batch,
    prepared: Vec<ToolCall<'_>>,
    request: &Request,
    state: &Mutex<State>,
    writer: Option<&super::RoundWriter>,
    trusted: bool,
) -> Result<Vec<(Value, Value)>> {
    let secret = request.secret.as_deref();
    let assistant_len = batch.assistant.to_string().len();
    let mut results: Vec<(Value, Value)> = Vec::new();
    let mut remaining = MAX_CONTEXT_BYTES.saturating_sub(body.to_string().len() + assistant_len);
    for (call, raw) in prepared.into_iter().zip(batch.calls.iter()) {
        ensure!(
            remaining > 0,
            "Tool conversation exceeds context byte limit"
        );
        let intent = intent::Intent::of(&call.args);
        let result = facade::route(&call, scope, trusted)
            .and_then(|routed| {
                if let Some(repeat_err) = loop_guard.check_before(&routed, external) {
                    return Ok(repeat_err);
                }
                let stated = (&routed, &intent);
                let out =
                    dispatch::execute_stated(scope, connector, external, stated, state, request)
                        .map(|val| spill_if_oversized(val, routed.id, &scope.cwd, trusted));
                match &out {
                    Ok(v) => loop_guard.record_outcome(&routed, external, v),
                    Err(e) => {
                        let as_err = tools::error_result(&e.to_string());
                        loop_guard.record_outcome(&routed, external, &as_err);
                    }
                }
                out
            })
            .unwrap_or_else(|error| {
                safe_tool_output(
                    tools::error_result(&redact(&error.to_string(), secret)),
                    secret,
                )
            });
        if call.name == "compact" && result["compacted"] == true {
            prefix.apply(
                request.wire,
                body,
                call.args["summary"]
                    .as_str()
                    .expect("validated summary")
                    .trim(),
            );
            let used_results: usize = results.iter().map(|(_, r)| r.to_string().len()).sum();
            remaining = MAX_CONTEXT_BYTES
                .saturating_sub(body.to_string().len() + assistant_len + used_results);
        }
        let bytes = result.to_string().len();
        results.push((raw.clone(), result));
        if let Some(writer) = writer {
            round_history::persist(writer, request.wire, batch, &results, external)?;
        }
        remaining = remaining
            .checked_sub(bytes)
            .context("Tool conversation exceeds context byte limit")?;
    }
    Ok(results)
}

fn register_tools(scope: &ToolScope, request: &Request, body: &mut Value, trusted: bool) {
    let tools = facade::definitions(scope, trusted);
    let core_count = tools.len();
    request.wire.register(body, tools);
    super::instructions::cache_core_tools(body, request, core_count);
}

fn prepare_calls<'a>(
    calls: &'a [Value],
    secret: Option<&str>,
    used: &mut BTreeSet<String>,
) -> Result<Vec<ToolCall<'a>>> {
    let mut prepared = Vec::new();
    for call in calls {
        let parsed = ToolCall::parse(call)?;
        ensure!(
            parsed.args.is_object(),
            "Function arguments must be an object"
        );
        ensure!(
            used.insert(parsed.id.to_owned()),
            "Provider reused a tool call ID"
        );
        ensure!(
            !contains_secret(call, secret) && !contains_secret(&parsed.args, secret),
            "Provider tool arguments contained a credential"
        );
        prepared.push(parsed);
    }
    Ok(prepared)
}

fn safe_tool_output(mut value: Value, secret: Option<&str>) -> Value {
    if value.to_string().len() > MAX_CONTEXT_BYTES / 2 {
        return tools::error_result(
            "Tool output exceeds this turn's context allowance. Narrow the request or use line/limit or offset/limit to retrieve pages.",
        );
    }
    if let Some(key) = secret {
        scrub(&mut value, key);
    }
    value
}

fn scrub(value: &mut Value, key: &str) {
    match value {
        Value::String(text) => *text = text.replace(key, "[redacted]"),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, key)),
        Value::Object(fields) => {
            fields.retain(|name, _| !name.contains(key));
            fields.values_mut().for_each(|item| scrub(item, key));
        }
        _ => {}
    }
}

fn redact(text: &str, secret: Option<&str>) -> String {
    secret.map_or_else(|| text.to_owned(), |key| text.replace(key, "[redacted]"))
}

pub(in crate::agent) fn ensure_active(state: &Mutex<State>) -> Result<()> {
    ensure!(
        !state.lock().expect("turn state mutex").cancelled,
        "Turn cancelled"
    );
    Ok(())
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
pub(in crate::agent) mod tests;
