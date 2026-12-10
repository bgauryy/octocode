//! One validated tool batch: run each call in order (independent reads together), journal the
//! results before the next call starts, and keep the conversation inside the context limit by
//! compacting instead of ending the turn.
use super::auto_compact::{Live, compact_turn};
use super::{
    Catalog, LoopGuard, MAX_CONTEXT_BYTES, Request, State, ToolCall, ToolScope, dispatch, facade,
    intent, parallel, redact, round_history, safe_tool_output, spill_if_oversized,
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
    pub pool: parallel::Pool,
    pub external: &'a mut Catalog,
    pub loop_guard: &'a mut LoopGuard,
    pub writer: Option<&'a RoundWriter>,
    pub trusted: bool,
}

fn room(live: &Live<'_>, assistant_len: usize, used: usize) -> usize {
    MAX_CONTEXT_BYTES.saturating_sub(live.body.to_string().len() + assistant_len + used)
}

/// Runs a batch. Consecutive independent editor reads run together ([`parallel`]); any other
/// call is a barrier that runs alone, so a mutation never overlaps a read in either direction.
pub(super) fn execute_batch(
    scope: &mut ToolScope,
    turn: &mut Turn<'_>,
    live: &mut Live<'_>,
    batch: &Batch,
    prepared: Vec<ToolCall<'_>>,
    request: &Request,
    state: &Mutex<State>,
) -> Result<Vec<(Value, Value)>> {
    let mut ledger = Ledger {
        assistant_len: batch.assistant.to_string().len(),
        used: 0,
        results: Vec::new(),
    };
    let safe: Vec<bool> = prepared
        .iter()
        .map(|call| {
            facade::route(call, scope, turn.trusted)
                .is_ok_and(|routed| parallel::parallel_safe(&routed, scope))
        })
        .collect();
    let mut calls = prepared.into_iter().zip(&batch.calls).zip(safe).peekable();
    while let Some(((call, raw), safe)) = calls.next() {
        let mut group = vec![(call, raw)];
        while safe && calls.peek().is_some_and(|(_, next_safe)| *next_safe) {
            let ((next, raw), _) = calls.next().expect("peeked call");
            group.push((next, raw));
        }
        if group.len() > 1 {
            run_reads(scope, turn, live, group, request, state, &mut ledger);
        } else {
            let (call, raw) = group.pop().expect("one call");
            let room_left = ledger.make_room(scope, live, request, state);
            let result = if room_left {
                run_call(scope, turn, &call, request, state)
            } else {
                tools::error_result(NOT_RUN)
            };
            if call.name == "compact" && result["compacted"] == true {
                let summary = call.args["summary"].as_str().expect("validated summary");
                live.prefix.apply(request.wire, live.body, summary.trim());
            }
            ledger.settle(scope, live, request, state, (raw, result));
        }
        if let Some(writer) = turn.writer {
            round_history::persist(
                writer,
                request.wire,
                batch,
                &ledger.results,
                turn.external,
                live.prefix.journal_stale(),
            )?;
        }
    }
    Ok(ledger.results)
}

/// The batch's results so far and the context bytes they take.
struct Ledger {
    assistant_len: usize,
    used: usize,
    results: Vec<(Value, Value)>,
}

impl Ledger {
    /// Whether any room is left for another result, compacting first when there is none.
    fn make_room(
        &self,
        scope: &mut ToolScope,
        live: &mut Live<'_>,
        request: &Request,
        state: &Mutex<State>,
    ) -> bool {
        room(live, self.assistant_len, self.used) > 0
            || (compact_turn(scope, request, live, state, Reason::Overflow)
                && room(live, self.assistant_len, self.used) > 0)
    }

    /// Records a result in call order, compacting or replacing it when it does not fit.
    fn settle(
        &mut self,
        scope: &mut ToolScope,
        live: &mut Live<'_>,
        request: &Request,
        state: &Mutex<State>,
        (raw, mut result): (&Value, Value),
    ) {
        let bytes = result.to_string().len();
        if bytes > room(live, self.assistant_len, self.used) {
            compact_turn(scope, request, live, state, Reason::Overflow);
        }
        if bytes > room(live, self.assistant_len, self.used) {
            result = tools::error_result(OUTPUT_DROPPED);
        }
        self.used += result.to_string().len();
        self.results.push((raw.clone(), result));
    }
}

/// A group of independent reads: loop-guard checks and outcomes are applied in call order, the
/// reads themselves run concurrently.
fn run_reads(
    scope: &mut ToolScope,
    turn: &mut Turn<'_>,
    live: &mut Live<'_>,
    group: Vec<(ToolCall<'_>, &Value)>,
    request: &Request,
    state: &Mutex<State>,
    ledger: &mut Ledger,
) {
    let secret = request.secret.as_deref();
    if !ledger.make_room(scope, live, request, state) {
        for (_, raw) in group {
            ledger.settle(
                scope,
                live,
                request,
                state,
                (raw, tools::error_result(NOT_RUN)),
            );
        }
        return;
    }
    let mut early: Vec<Option<Value>> = Vec::new();
    let mut jobs = Vec::new();
    let mut raws = Vec::new();
    for (call, raw) in &group {
        let routed = facade::route(call, scope, turn.trusted).expect("checked parallel-safe route");
        early.push(turn.loop_guard.check_before(&routed, turn.external));
        if early.last().is_some_and(Option::is_none) {
            jobs.push((routed, intent::Intent::of(&call.args)));
        }
        raws.push(*raw);
    }
    let outcomes = parallel::run(
        scope,
        (turn.connector, &mut turn.pool),
        &jobs,
        (request, turn.trusted),
        state,
    );
    let mut ran = jobs.iter().zip(outcomes);
    for (raw, early) in raws.into_iter().zip(early) {
        let result = early.unwrap_or_else(|| {
            let ((routed, _), out) = ran.next().expect("one outcome per job");
            let value = out.unwrap_or_else(|error| {
                safe_tool_output(
                    tools::error_result(&redact(&error.to_string(), secret)),
                    secret,
                )
            });
            turn.loop_guard
                .record_outcome(routed, turn.external, &value);
            value
        });
        ledger.settle(scope, live, request, state, (raw, result));
    }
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
            safe_tool_output(
                tools::error_result(&redact(&error.to_string(), secret)),
                secret,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::super::auto_compact::ContextGate;
    use super::super::prepare_calls;
    use super::*;
    use crate::direct::{Wire, compact};
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn a_batch_at_the_context_limit_compacts_and_keeps_running_instead_of_failing() {
        let wire = Wire::OpenAiChat;
        let start = json!({"model":"m","messages":[{"role":"system","content":"sys"},{"role":"user","content":"task"}]});
        let mut prefix = compact::Prefix::new(wire, &start);
        let mut body = start;
        let rows = body["messages"].as_array_mut().unwrap();
        let huge = "x".repeat(MAX_CONTEXT_BYTES);
        rows.push(json!({"role":"assistant","tool_calls":[{"id":"old","type":"function","function":{"name":"search","arguments":"{}"}}]}));
        rows.push(json!({"role":"tool","tool_call_id":"old","content":huge}));
        for i in 0..3 {
            rows.push(json!({"role":"assistant","tool_calls":[{"id":format!("r{i}"),"type":"function","function":{"name":"search","arguments":"{}"}}]}));
            rows.push(json!({"role":"tool","tool_call_id":format!("r{i}"),"content":"small"}));
        }
        let call = json!({"id":"c1","type":"function","function":{"name":"plan_missing","arguments":"{}"}});
        let batch = Batch {
            assistant: json!({"role":"assistant","tool_calls":[call.clone()]}),
            calls: vec![call],
        };
        let updates = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&updates);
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
            host_request: Box::new(|method, _, _| {
                assert_eq!(method, compact::METHOD);
                Ok(json!({"compacted": false}))
            }),
            update: Box::new(move |u| {
                seen.lock().unwrap().push(u);
                Ok(())
            }),
        };
        let (mut connector, mut external, mut loop_guard) =
            (None, Catalog::default(), LoopGuard::default());
        let mut turn = Turn {
            connector: &mut connector,
            pool: parallel::Pool::default(),
            external: &mut external,
            loop_guard: &mut loop_guard,
            writer: None,
            trusted: false,
        };
        let mut gate = ContextGate::default();
        let mut live = Live {
            prefix: &mut prefix,
            body: &mut body,
            gate: &mut gate,
        };
        let request = crate::direct::tests::request(String::new(), wire);
        let state = Mutex::new(State::default());
        let prepared =
            prepare_calls(&batch.calls, None, &mut std::collections::BTreeSet::new()).unwrap();
        let results = execute_batch(
            &mut scope, &mut turn, &mut live, &batch, prepared, &request, &state,
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        assert!(!results[0].1.to_string().contains("Not run"));
        assert!(live.body.to_string().len() < MAX_CONTEXT_BYTES / 2);
        assert!(
            updates
                .lock()
                .unwrap()
                .iter()
                .any(|u| u["sessionUpdate"] == compact::STATUS_UPDATE
                    && u["status"] == "completed"
                    && u["reason"] == "overflow")
        );
    }
}
