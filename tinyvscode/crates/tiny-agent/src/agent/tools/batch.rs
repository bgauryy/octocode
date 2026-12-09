//! One validated tool batch: run each call in order, journal each result before the next call,
//! and keep the conversation inside the context limit by compacting instead of ending the turn.
use super::auto_compact::{Live, compact_turn};
use super::{
    Catalog, LoopGuard, MAX_CONTEXT_BYTES, Request, State, ToolCall, ToolScope, dispatch, facade,
    intent, redact, round_history, safe_tool_output, spill_if_oversized,
};
use crate::direct::{RoundWriter, compact::Reason, tool_wire::Batch};
use crate::{LocalStream, tools};
use anyhow::Result;
use serde_json::Value;
use std::{io::BufReader, sync::Mutex};

const NOT_RUN: &str = "Not run: the conversation has no room left for this call's output, even after compacting. Finish with the evidence you have or make a smaller request.";
const OUTPUT_DROPPED: &str = "The call ran, but its output did not fit the remaining context, even after compacting. Verify its effect with a narrower request (`line`/`limit`, `offset`/`limit`) before repeating it.";

/// Per-turn tool state shared by every batch.
pub(super) struct Turn<'a> {
    pub connector: &'a mut Option<BufReader<LocalStream>>,
    pub external: &'a mut Catalog,
    pub loop_guard: &'a mut LoopGuard,
    pub writer: Option<&'a RoundWriter>,
    pub trusted: bool,
}

fn room(live: &Live<'_>, assistant_len: usize, used: usize) -> usize {
    MAX_CONTEXT_BYTES.saturating_sub(live.body.to_string().len() + assistant_len + used)
}

pub(super) fn execute_batch(
    scope: &mut ToolScope,
    turn: &mut Turn<'_>,
    live: &mut Live<'_>,
    batch: &Batch,
    prepared: Vec<ToolCall<'_>>,
    request: &Request,
    state: &Mutex<State>,
) -> Result<Vec<(Value, Value)>> {
    let assistant_len = batch.assistant.to_string().len();
    let mut results: Vec<(Value, Value)> = Vec::new();
    let mut used = 0;
    for (call, raw) in prepared.into_iter().zip(batch.calls.iter()) {
        let mut remaining = room(live, assistant_len, used);
        if remaining == 0 && compact_turn(scope, request, live, state, Reason::Overflow) {
            remaining = room(live, assistant_len, used);
        }
        let mut result = if remaining == 0 {
            tools::error_result(NOT_RUN)
        } else {
            run_call(scope, turn, &call, request, state)
        };
        if call.name == "compact" && result["compacted"] == true {
            let summary = call.args["summary"].as_str().expect("validated summary");
            live.prefix.apply(request.wire, live.body, summary.trim());
            remaining = room(live, assistant_len, used);
        }
        if result.to_string().len() > remaining
            && compact_turn(scope, request, live, state, Reason::Overflow)
        {
            remaining = room(live, assistant_len, used);
        }
        if result.to_string().len() > remaining {
            result = tools::error_result(OUTPUT_DROPPED);
        }
        used += result.to_string().len();
        results.push((raw.clone(), result));
        if let Some(writer) = turn.writer {
            round_history::persist(writer, request.wire, batch, &results, turn.external)?;
        }
    }
    Ok(results)
}

fn run_call(
    scope: &mut ToolScope,
    turn: &mut Turn<'_>,
    call: &ToolCall<'_>,
    request: &Request,
    state: &Mutex<State>,
) -> Value {
    let secret = request.secret.as_deref();
    let intent = intent::Intent::of(&call.args);
    facade::route(call, scope, turn.trusted)
        .and_then(|routed| {
            if let Some(repeat_err) = turn.loop_guard.check_before(&routed, turn.external) {
                return Ok(repeat_err);
            }
            let stated = (&routed, &intent);
            let out = dispatch::execute_stated(
                scope,
                turn.connector,
                turn.external,
                stated,
                state,
                request,
            )
            .map(|val| spill_if_oversized(val, routed.id, &scope.cwd, turn.trusted));
            match &out {
                Ok(v) => turn.loop_guard.record_outcome(&routed, turn.external, v),
                Err(e) => {
                    let as_err = tools::error_result(&e.to_string());
                    turn.loop_guard
                        .record_outcome(&routed, turn.external, &as_err);
                }
            }
            out
        })
        .unwrap_or_else(|error| {
            safe_tool_output(tools::error_result(&redact(&error.to_string(), secret)), secret)
        })
}
