use super::super::super::worker_capabilities::WorkerCapabilities;
use super::{
    Finding, LoopGuard, Mutex, Progress, Request, Result, State, ToolCall, ToolScope, Value,
    a2a_tool, closing_text, connector_call, facade, memory_tool, prepare_calls,
    push_final_round_notice, redact, round_history, safe_tool_output, tools, transport,
};
use anyhow::bail;
use std::collections::BTreeSet;
const MAX_RESEARCH_ROUNDS: usize = 6;
pub(super) fn run_research_worker(
    request: &Request,
    scope: &mut ToolScope,
    trusted: bool,
    state: &Mutex<State>,
    progress: &Progress<'_>,
) -> Result<Finding> {
    anyhow::ensure!(
        scope.socket.is_some(),
        "Research workers require an editor connection; choose context mode explicitly for supplied evidence only"
    );
    anyhow::ensure!(
        trusted || progress.grants.is_empty(),
        "Worker grants require a trusted workspace"
    );
    let mut conn = None;
    let mut external = scope.catalog(trusted, &mut conn, state)?;
    super::super::super::worker_grants::connect(
        progress.grants,
        scope,
        &mut external,
        &progress.parent_perms.lock().expect("parent permissions"),
        state,
    )?;
    let (mut body, _) = super::super::super::prefix::body(request, scope, trusted, &external)?;
    let mut definitions = WorkerCapabilities::Research.definitions(scope, trusted, &external);
    definitions.extend(super::super::super::worker_grants::definitions(
        progress.grants,
        scope,
        &external,
    ));
    request.wire.register(&mut body, definitions);
    let mut used = BTreeSet::new();
    let mut tool_errors = 0;
    let mut loop_guard = LoopGuard::default();

    for round in 0..MAX_RESEARCH_ROUNDS {
        let last = round + 1 == MAX_RESEARCH_ROUNDS;
        if last {
            push_final_round_notice(request.wire, &mut body);
        }
        let reply = transport::send_tool_step(request, &mut body, state)?;
        let batch = request.wire.batch(&reply, round)?;
        if batch.is_none() || last {
            return Ok(Finding {
                text: closing_text(request, &reply, batch.is_some())?,
                rounds: round + 1,
                incomplete: batch.is_some(),
                tool_errors,
            });
        }
        let batch = batch.expect("checked tool batch");
        let secret = request.secret.as_deref();
        let prepared = prepare_calls(&batch.calls, secret, &mut used)?;
        progress.note(request, &reply);
        let results: Vec<_> = prepared
            .into_iter()
            .zip(batch.calls.iter())
            .map(|(call, raw)| {
                let out = progress.timed(round + 1, &call, || {
                    if matches!(call.name, "mcp" | "skill") {
                        return super::super::super::worker_grants::execute(
                            progress.grants,
                            progress.parent_perms,
                            scope,
                            (&mut conn, &mut external),
                            &call,
                            request,
                            state,
                        )
                        .unwrap_or_else(|e| tools::error_result(&redact(&e.to_string(), secret)));
                    }
                    exec_readonly_call(
                        scope,
                        &mut conn,
                        &external,
                        &mut loop_guard,
                        &call,
                        request,
                        state,
                    )
                    .unwrap_or_else(|e| {
                        safe_tool_output(
                            tools::error_result(&redact(&e.to_string(), secret)),
                            secret,
                        )
                    })
                });
                (raw.clone(), out)
            })
            .collect();
        tool_errors += results
            .iter()
            .filter(|(_, result)| result["isError"] == true)
            .count();
        round_history::finish(
            request.wire,
            &mut body,
            batch.assistant,
            results,
            &external,
            None,
        );
    }
    bail!("Swarm research worker ran no rounds")
}

fn exec_readonly_call(
    scope: &ToolScope,
    conn: &mut Option<std::io::BufReader<crate::LocalStream>>,
    external: &super::super::super::Catalog,
    loop_guard: &mut LoopGuard,
    call: &ToolCall<'_>,
    request: &Request,
    state: &Mutex<State>,
) -> Result<Value> {
    let routed = facade::route(call, scope, true)?;
    WorkerCapabilities::Research.authorize(&routed)?;
    if let Some(dup) = loop_guard.check_before(&routed, external) {
        return Ok(dup);
    }
    super::super::super::hooks::before(scope, conn, &routed, request.secret.as_deref(), state)?;
    let outcome = (|| match routed.name {
        "read" | "search" | "context" | "lsp" | "ocr" => {
            connector_call(scope, conn, &routed, state)
        }
        memory_tool::NAME if memory_tool::is_read_only(&routed.args) => {
            memory_tool::execute(scope, conn, &routed.args, request.secret.as_deref(), state)
        }
        a2a_tool::NAME if a2a_tool::is_read_only(&routed.args) => {
            a2a_tool::execute(scope, conn, &routed.args, request, state)
        }
        other => bail!(
            "Tool `{other}` is disallowed in read-only swarm workers; use read/search/lsp/memory/a2a-read"
        ),
    })();
    let val = super::super::super::hooks::after(
        scope,
        conn,
        &routed,
        outcome,
        request.secret.as_deref(),
        state,
    )?;
    let out = safe_tool_output(val, request.secret.as_deref());
    loop_guard.record_outcome(&routed, external, &out);
    Ok(out)
}
