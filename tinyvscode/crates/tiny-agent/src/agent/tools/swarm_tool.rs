//! Parallel `swarm` tool (`1..=4` concurrent subagents) sharing the parent's KV-cached prefix
//! and enforcing structured `{plan, goals, kpis, references}` briefs.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Request, State, ToolScope, connector, ensure_active};
use crate::direct::{binding, permissions::SessionPermissions};
use crate::memory::looks_like_secret;
use crate::tools::validate;

#[path = "swarm_progress.rs"]
mod progress;
#[path = "swarm_worker.rs"]
mod worker;
#[path = "swarm_worktree.rs"]
mod worktree;

pub(in crate::agent) const NAME: &str = "swarm";
const MAX_WORKERS: usize = 4;
const MAX_SWARM_CALLS_PER_TURN: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WorkerMode {
    #[default]
    Research,
    Context,
    Worktree,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkerSpec {
    id: Option<String>,
    role: Option<String>,
    model: Option<String>,
    mode: Option<WorkerMode>,
    task_id: Option<String>,
    plan: String,
    goals: String,
    kpis: Vec<String>,
    references: Vec<String>,
    #[serde(default)]
    grants: Vec<super::worker_grants::Grant>,
}

pub(in crate::agent) fn schema() -> Value {
    let s = json!({"type": "string", "minLength": 1});
    let req_list =
        |max: usize| json!({"type": "array", "minItems": 1, "maxItems": max, "items": s});
    let mode = json!({"type": "string", "enum": ["research", "context", "worktree"]});
    let props = json!({"id": s, "role": s, "model": s, "mode": mode, "taskId": s, "plan": s, "goals": s, "kpis": req_list(8), "references": req_list(16), "grants": super::worker_grants::schema()});
    let item = json!({"type": "object", "required": ["plan", "goals", "kpis", "references"], "additionalProperties": false, "properties": props});
    let workers = json!({"type": "array", "minItems": 1, "maxItems": MAX_WORKERS, "items": item});
    json!({"type": "object", "required": ["workers"], "additionalProperties": false, "properties": {"includeHistory": {"type": "boolean"}, "workers": workers}})
}

pub(in crate::agent) fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": NAME,
            "description": "Spawn 1..=4 parallel subagents (`mode`: `research` <=6 read/lsp/memory rounds, 1-step warm-KV `context`, or isolated CoW `worktree` returning diff `patch`; opt `model` and existing A2A `taskId` to claim/settle; research-only exact revision-pinned `grants` for MCP/skill reads; external peers -> `a2a`). Each worker MUST specify `plan`, `goals`, measurable `kpis`, and `path:line` `references`.",
            "parameters": schema()
        }
    })
}

fn worker_id(spec: &WorkerSpec, idx: usize) -> String {
    spec.id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("worker-{}", idx + 1), str::to_owned)
}

pub(in crate::agent) fn validate_args(args: &Value, secret: Option<&str>) -> Result<()> {
    validate(&schema(), args, "arguments").map_err(anyhow::Error::msg)?;
    ensure!(
        !looks_like_secret(&args.to_string(), secret),
        "Swarm brief contains a secret"
    );
    let raw = args["workers"]
        .as_array()
        .context("`workers` must be an array")?;
    let mut seen = BTreeSet::new();
    for (idx, item) in raw.iter().enumerate() {
        let spec: WorkerSpec =
            serde_json::from_value(item.clone()).context("Invalid swarm worker")?;
        ensure!(
            seen.insert(worker_id(&spec, idx)),
            "Duplicate swarm worker `id`"
        );
        ensure!(
            !spec.plan.trim().is_empty() && !spec.goals.trim().is_empty(),
            "Empty `plan` or `goals`"
        );
    }
    Ok(())
}

struct SwarmEnv<'a> {
    request: &'a Request,
    trusted: bool,
    include_history: bool,
    parent_perms: &'a Mutex<SessionPermissions>,
    board: &'a progress::Board,
}

type PreparedWorker = (WorkerSpec, ToolScope, Arc<Mutex<State>>);

fn prepare_workers(
    scope: &ToolScope,
    request: &Request,
    args: &Value,
    state: &Mutex<State>,
) -> Result<Vec<PreparedWorker>> {
    let specs: Vec<WorkerSpec> = serde_json::from_value(args["workers"].clone())?;
    for spec in &specs {
        ensure!(
            spec.grants.is_empty() || spec.mode.unwrap_or_default() == WorkerMode::Research,
            "Extension grants require research mode; worktree tools must remain sandbox-bound"
        );
        if let Some(m) = spec
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let ok = m == request.model
                || scope
                    .harness
                    .as_ref()
                    .is_some_and(|h| h.models.iter().any(|c| c == m));
            ensure!(
                ok,
                "Swarm worker model `{m}` is not in this profile's configured models; omit `model` or choose a configured profile model"
            );
        }
    }
    let (binding, trusted) = {
        let parent = state.lock().expect("turn state mutex");
        (parent.binding.clone(), parent.trusted)
    };
    let prepared: Vec<_> = specs
        .into_iter()
        .enumerate()
        .map(|(i, spec)| {
            let pid = format!("{}#{}", scope.client_name, worker_id(&spec, i));
            let ws = Arc::new(Mutex::new(State {
                binding: binding.clone(),
                trusted,
                ..State::default()
            }));
            (spec, make_worker_scope(scope, pid), ws)
        })
        .collect();
    let mut st = state.lock().expect("turn state mutex");
    ensure!(!st.cancelled, "Turn cancelled");
    ensure!(
        st.swarm_calls < MAX_SWARM_CALLS_PER_TURN,
        "Turn reached its {MAX_SWARM_CALLS_PER_TURN}-swarm delegation budget; synthesize existing findings or finish"
    );
    st.swarm_calls += 1;
    st.swarm_workers = prepared.iter().map(|(_, _, s)| Arc::clone(s)).collect();
    Ok(prepared)
}

pub(in crate::agent) fn execute(
    scope: &mut ToolScope,
    connector: &mut Option<std::io::BufReader<crate::LocalStream>>,
    call_id: &str,
    args: &Value,
    request: &Request,
    state: &Mutex<State>,
) -> Result<Value> {
    ensure_active(state)?;
    binding::authorize(state)?;
    validate_args(args, request.secret.as_deref())?;
    let trusted = connector::trusted_workspace(scope, connector, state)?;
    let wt_count = args["workers"]
        .as_array()
        .map_or(0, |w| w.iter().filter(|x| x["mode"] == "worktree").count());
    if wt_count > 0 {
        ensure!(
            trusted && scope.harness.is_some(),
            "Swarm `mode: \"worktree\"` requires an attached trusted git workspace"
        );
        crate::direct::permissions::authorize_call(
            &scope.permissions,
            &mut scope.host_request,
            "swarm-worktree",
            &format!(
                "Spawn {wt_count} isolated CoW git worktree worker(s) in {}",
                scope.cwd
            ),
            &crate::direct::permissions::PermissionScope::WorkspaceUi {
                cwd: scope.cwd.clone(),
                tool: "swarm:worktree".to_owned(),
            },
            state,
        )?;
    }
    let parent_perms = Arc::clone(&scope.permissions);
    let prepared = prepare_workers(scope, request, args, state)?;
    let (ping, pings) = std::sync::mpsc::channel();
    let board = Arc::new(progress::Board::new(seats(&prepared, request), ping));
    let stops = Arc::clone(&board);
    state.lock().expect("turn state mutex").swarm_stop = Some((
        call_id.to_owned(),
        Arc::new(move |worker_id: &str| {
            let worker = stops
                .stop(worker_id)
                .with_context(|| format!("No running swarm worker `{worker_id}`"))?;
            crate::direct::Turn(worker).cancel();
            Ok(())
        }),
    ));
    let env = SwarmEnv {
        request,
        trusted,
        include_history: args.get("includeHistory").and_then(Value::as_bool) == Some(true),
        parent_perms: &parent_perms,
        board: &board,
    };
    let child_states: Vec<Arc<Mutex<State>>> =
        prepared.iter().map(|(_, _, s)| Arc::clone(s)).collect();
    let env_ref = &env;
    let mut outcomes: Vec<Value> = std::thread::scope(|s| {
        let handles: Vec<_> = prepared
            .into_iter()
            .enumerate()
            .map(|(i, (spec, cs, ws))| {
                s.spawn(move || worker::run_tracked(i, &spec, cs, env_ref, &ws))
            })
            .collect();
        progress::relay(
            &mut scope.update,
            call_id,
            &board,
            &pings,
            (state, &request.model),
        );
        handles
            .into_iter()
            .map(|h| {
                h.join().unwrap_or_else(
                    |_| json!({"status": "failed", "error": "Swarm worker thread panicked"}),
                )
            })
            .collect()
    });
    stamp_spend(&mut outcomes, &board);
    {
        let mut st = state.lock().expect("turn state mutex");
        st.swarm_stop = None;
        st.swarm_workers.clear();
        for ws in &child_states {
            st.cache
                .merge(&ws.lock().expect("worker state mutex").cache);
        }
    }
    ensure_active(state)?;
    let completed = outcomes
        .iter()
        .filter(|o| o["status"] == "completed")
        .count();
    let payload = json!({"total": outcomes.len(), "completed": completed, "workers": outcomes});
    // The settled rows travel beside the content: the card keeps them, the model does not.
    Ok(json!({
        "content": [{ "type": "text", "text": payload.to_string() }],
        (FINAL_FRAME): board.snapshot(true),
    }))
}

/// Each worker's board seat: id, role, effective mode, model and its turn state.
/// Result key of a swarm call's settled rows; dispatch moves them onto the completed card.
pub(in crate::agent) const FINAL_FRAME: &str = "_tinyeditor/swarmFrame";

fn seats(prepared: &[PreparedWorker], request: &Request) -> Vec<progress::Seat> {
    prepared
        .iter()
        .enumerate()
        .map(|(i, (spec, scope, ws))| {
            let mode = worker::effective_mode(spec, scope);
            let role = spec.role.clone().unwrap_or_else(|| "subagent".to_owned());
            let model = spec
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or(&request.model)
                .to_owned();
            let mode = json!(mode).as_str().unwrap_or_default().to_owned();
            let brief = json!({
                "plan": spec.plan, "goals": spec.goals, "kpis": spec.kpis, "references": spec.references,
            });
            (worker_id(spec, i), role, mode, model, Arc::clone(ws), brief)
        })
        .collect()
}

/// Each worker's result carries its time, model and token spend from the board.
fn stamp_spend(outcomes: &mut [Value], board: &progress::Board) {
    let rows = board.snapshot(false);
    for (outcome, row) in outcomes
        .iter_mut()
        .zip(rows["workers"].as_array().into_iter().flatten())
    {
        for key in [
            "model",
            "elapsedMs",
            "startedAt",
            "toolCalls",
            "modelRequests",
            "inputTokens",
            "outputTokens",
            "cacheReadTokens",
            "cacheWriteTokens",
        ] {
            outcome[key] = row[key].clone();
        }
    }
}

fn make_worker_scope(parent: &ToolScope, worker_peer_id: String) -> ToolScope {
    ToolScope {
        client_name: worker_peer_id,
        selected_skill: None,
        harness: parent.harness.clone(),
        cwd: parent.cwd.clone(),
        socket: parent.socket.clone(),
        external: parent.external.clone(),
        hot_mcp: parent.hot_mcp.clone(),
        can_bash: parent.can_bash,
        permissions: Arc::new(Mutex::new(SessionPermissions::read_only())),
        host_request: Box::new(|_, _, _| {
            bail!("Swarm workers run read-only without interactive prompts")
        }),
        update: Box::new(|_| Ok(())),
    }
}

#[cfg(test)]
#[path = "swarm_round_tests.rs"]
mod round_tests;
#[cfg(test)]
#[path = "swarm_tests.rs"]
mod tests;
