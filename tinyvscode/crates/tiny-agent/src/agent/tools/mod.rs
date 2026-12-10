//! Provider function calls over the pinned local editor connector.
use super::{MAX_CONTEXT_BYTES, Request, State, binding, skill_receipt, transport};
use crate::{LocalStream, rpc, tools};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::BufReader, path::PathBuf, sync::Mutex};

pub(in crate::agent) mod a2a_tool;
pub(in crate::agent) mod ask;
mod auto_compact;
mod batch;
pub(in crate::agent) mod codemod;
pub(in crate::agent) mod connector;
mod dispatch;
mod display;
mod parallel;
mod replay;
pub(in crate::agent) mod steer;
pub(in crate::agent) mod turn_usage;
pub(in crate::agent) use display::Texts;
pub(in crate::agent) mod external;
pub(in crate::agent) mod facade;
mod guardrails;
mod hooks;
pub(in crate::agent) mod memory_tool;
pub(in crate::agent) mod plan_tool;
pub(in crate::agent) mod swarm_tool;
use auto_compact::{ContextGate, Live, maybe_auto_compact, send_round};
use dispatch::execute;
use external::Catalog;
use guardrails::{LoopGuard, check_turn_budget, maybe_inject_context_pressure, spill_if_oversized};
pub(in crate::agent) mod prefix;
mod terminal;
pub(in crate::agent) mod worker_capabilities;
mod worker_grants;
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
    state.lock().expect("turn state mutex").trusted = trusted;
    a2a_tool::set_turn_presence(scope, trusted, &request.model, crate::a2a::PeerStatus::Busy);
    let wire = request.wire;
    let mut external = scope.catalog(trusted, &mut connector, state)?;
    let (mut body, mut prefix) = prefix::body(request, scope, trusted, &external)?;
    let journaled_prompt = body.to_string().len();
    selected_skill::activate(
        scope,
        &mut connector,
        &mut external,
        request,
        state,
        &mut body,
        trusted,
    )?;
    if body.to_string().len() != journaled_prompt {
        // The journal keeps the prompt without the selected skill the model reads beside it.
        prefix.diverge_journal();
    }
    register_tools(scope, request, &mut body, trusted, &external);
    replay::cut_since_previous(scope, request, (&mut body, &mut prefix), state);
    let mut used = BTreeSet::new();
    let mut loop_guard = LoopGuard::default();
    let mut gate = ContextGate::default();
    let mut exchange = Vec::new();
    let writer = state.lock().expect("turn state mutex").round_writer.clone();
    let mut turn = batch::Turn {
        connector: &mut connector,
        pool: parallel::Pool::default(),
        external: &mut external,
        loop_guard: &mut loop_guard,
        writer: writer.as_ref(),
        trusted,
    };
    let mut live = Live {
        prefix: &mut prefix,
        body: &mut body,
        gate: &mut gate,
    };
    for round in 0..MAX_MODEL_REQUESTS {
        check_turn_budget(scope, state, round)?;
        let reply = send_round(scope, request, &mut live, state)?;
        turn_usage::gauge(request, state);
        let sent = live.prefix.edits();
        let Some(batch) = wire.batch(&reply, round)? else {
            if paused(wire, &reply, round, live.body) {
                // The journal records no partial reply; later turns replay without it.
                live.prefix.diverge_journal();
                continue;
            }
            // After tool rounds a model may end without closing text; the turn still succeeded.
            let text = if round == 0 && !steer::pending(state) {
                wire.decode(&reply)?
            } else {
                wire.final_text(&reply)?
            };
            if !steer::pending(state) {
                return Ok((redact(&text, request.secret.as_deref()), exchange));
            }
            let text = redact(&text, request.secret.as_deref());
            let kept = (writer.as_ref(), &mut exchange);
            steer::resume(scope, (wire, &reply, &text), kept, &mut live, state)?;
            continue;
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
        show_commentary(scope, wire, &reply)?;
        let results = batch::execute_batch(
            scope, &mut turn, &mut live, &batch, prepared, request, state,
        )?;
        round_history::finish_round(
            &mut live,
            wire,
            (batch.assistant, sent),
            results,
            turn.external,
            writer.is_none().then_some(&mut exchange),
        );
        between_rounds(scope, request, &mut live, state, (trusted, &reply));
        turn_usage::tick(&mut scope.update, state, &request.model, &mut None, true);
    }
    bail!("The turn reached its model request limit")
}

/// Appends what arrived during the round (peer messages, steer messages), compacts when due and
/// warns of context pressure. Rows appended here that the journal does not record (all but steer
/// messages, which it records in place) make later turns replay this turn without its thinking.
fn between_rounds(
    scope: &mut ToolScope,
    request: &Request,
    live: &mut Live<'_>,
    state: &Mutex<State>,
    (trusted, reply): (bool, &Value),
) {
    let wire = request.wire;
    let rows = |live: &Live<'_>| live.body[wire.rows_key()].as_array().map_or(0, Vec::len);
    let journaled = rows(live);
    a2a_tool::inject_between_round_inbox(scope, trusted, wire, live.body);
    let unrecorded = rows(live) != journaled;
    steer::inject(scope, wire, live.body, state);
    let round_in = prompt_tokens(&reply["usage"]);
    maybe_auto_compact(scope, request, live, state, round_in);
    let before_pressure = rows(live);
    maybe_inject_context_pressure(
        scope,
        wire,
        live.body,
        round_in,
        &mut live.gate.warned_pressure,
    );
    if unrecorded || rows(live) != before_pressure {
        live.prefix.diverge_journal();
    }
}

/// An Anthropic `pause_turn` keeps its partial blocks and asks for the rest in the same turn.
fn paused(wire: crate::direct::Wire, reply: &Value, round: usize, body: &mut Value) -> bool {
    let paused = matches!(wire, crate::direct::Wire::AnthropicMessages { .. })
        && reply["stop_reason"] == "pause_turn"
        && round + 1 < MAX_MODEL_REQUESTS;
    if paused && let Some(rows) = body[wire.rows_key()].as_array_mut() {
        rows.push(json!({ "role": "assistant", "content": reply["content"] }));
    }
    paused
}

/// The visible text a model wrote beside its tool calls.
fn show_commentary(scope: &mut ToolScope, wire: crate::direct::Wire, reply: &Value) -> Result<()> {
    let commentary = wire.public_text(reply);
    if !commentary.is_empty() {
        (scope.update)(
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":commentary}}),
        )?;
    }
    Ok(())
}

fn register_tools(
    scope: &ToolScope,
    request: &Request,
    body: &mut Value,
    trusted: bool,
    catalog: &Catalog,
) {
    let tools = facade::definitions(scope, trusted, catalog);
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

/// How large the prompt of a round was. Anthropic splits it: `input_tokens` counts only what
/// came after the last cache breakpoint, and cache reads and writes are reported beside it,
/// so a well-cached prompt would look nearly empty and never trigger compaction. `OpenAI`'s
/// `prompt_tokens` already counts its cached part.
fn prompt_tokens(usage: &Value) -> Option<u64> {
    usage["input_tokens"]
        .as_u64()
        .map(|fresh| {
            fresh
                + usage["cache_read_input_tokens"].as_u64().unwrap_or(0)
                + usage["cache_creation_input_tokens"].as_u64().unwrap_or(0)
        })
        .or_else(|| usage["prompt_tokens"].as_u64())
}

#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
pub(in crate::agent) mod tests;
