//! Concurrent execution of a batch's independent editor reads (`read`, `search`, `context`,
//! `lsp`, `diagnostics`): up to [`MAX_PARALLEL`] at once, each on its own editor connection,
//! results in call order. Every other tool is a barrier and runs alone, in order.
use std::io::BufReader;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{
    Request, State, ToolCall, ToolScope, connector_call, display, ensure_active, intent,
    safe_tool_output, spill_if_oversized,
};
use crate::{LocalStream, tools};

pub(super) const MAX_PARALLEL: usize = 4;
const READS: &[&str] = &["read", "search", "context", "lsp", "diagnostics", "ocr"];
const POLL: Duration = Duration::from_millis(50);

/// Whether a routed call is an editor read that may run beside the others of its batch.
pub(super) fn parallel_safe(routed: &ToolCall<'_>, scope: &ToolScope) -> bool {
    scope.socket.is_some()
        && !super::hooks::matches(scope, routed.name)
        && READS.contains(&routed.name)
        && tools::find(routed.name).is_some_and(|spec| spec.read_only)
}

/// Extra editor connections kept across the rounds of one turn.
#[derive(Default)]
pub(super) struct Pool(Vec<BufReader<LocalStream>>);

/// A routed read and the statements its model call made about it.
pub(super) type Job<'c> = (ToolCall<'c>, intent::Intent);

/// The editor-only view of `scope` that reader threads share.
fn reader_scope(scope: &ToolScope) -> ToolScope {
    ToolScope {
        client_name: scope.client_name.clone(),
        selected_skill: None,
        harness: None,
        cwd: scope.cwd.clone(),
        socket: scope.socket.clone(),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::clone(&scope.permissions),
        host_request: Box::new(|_, _, _| bail!("Parallel reads make no host requests")),
        update: Box::new(|_| Ok(())),
    }
}

/// Runs `jobs` concurrently and returns each outcome in job order. Card updates reach the
/// client as each call moves; Stop shuts every connection so in-flight reads end at once.
pub(super) fn run(
    scope: &mut ToolScope,
    (primary, pool): (&mut Option<BufReader<LocalStream>>, &mut Pool),
    jobs: &[Job<'_>],
    (request, trusted): (&Request, bool),
    state: &Mutex<State>,
) -> Vec<Result<Value>> {
    let workers = jobs.len().min(MAX_PARALLEL);
    let socket = scope.socket.clone().unwrap_or_default();
    let mut conns: Vec<Option<BufReader<LocalStream>>> = vec![primary.take()];
    while conns.len() < workers {
        conns.push(
            pool.0
                .pop()
                .or_else(|| LocalStream::connect(&socket).ok().map(BufReader::new)),
        );
    }
    let stops: Vec<LocalStream> = conns
        .iter()
        .flatten()
        .filter_map(|c| c.get_ref().try_clone().ok())
        .collect();
    let readers: Vec<ToolScope> = conns.iter().map(|_| reader_scope(scope)).collect();
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let outcomes: Mutex<Vec<Option<Result<Value>>>> =
        Mutex::new((0..jobs.len()).map(|_| None).collect());
    let (tx, rx) = mpsc::channel::<Value>();
    let returned = std::thread::scope(|s| {
        let handles: Vec<_> = conns
            .into_iter()
            .zip(readers)
            .map(|(mut conn, readers)| {
                let (tx, next, done, outcomes) = (tx.clone(), &next, &done, &outcomes);
                s.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::SeqCst);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            run_one(&readers, &mut conn, job, (request, trusted), state, &tx)
                        }))
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("The read stopped unexpectedly")));
                        outcomes.lock().expect("parallel outcomes")[index] = Some(out);
                        done.fetch_add(1, Ordering::SeqCst);
                    }
                    conn
                })
            })
            .collect();
        drop(tx);
        let mut stopped = false;
        while done.load(Ordering::SeqCst) < jobs.len() {
            if let Ok(update) = rx.recv_timeout(POLL) {
                let _ = (scope.update)(update);
            }
            if !stopped && state.lock().expect("turn state mutex").cancelled {
                for stream in &stops {
                    let _ = stream.shutdown();
                }
                stopped = true;
            }
        }
        let returned: Vec<_> = handles.into_iter().filter_map(|h| h.join().ok()).collect();
        for update in rx.try_iter() {
            let _ = (scope.update)(update);
        }
        returned
    });
    let mut returned = returned.into_iter();
    *primary = returned.next().flatten();
    pool.0.extend(returned.flatten());
    outcomes
        .into_inner()
        .expect("parallel outcomes")
        .into_iter()
        .map(|out| out.unwrap_or_else(|| Err(anyhow::anyhow!("The read did not run"))))
        .collect()
}

fn run_one(
    scope: &ToolScope,
    conn: &mut Option<BufReader<LocalStream>>,
    (routed, intent): &Job<'_>,
    (request, trusted): (&Request, bool),
    state: &Mutex<State>,
    tx: &mpsc::Sender<Value>,
) -> Result<Value> {
    let secret = request.secret.as_deref();
    let update = |status: &str| intent.decorate(display::tool(routed, status));
    let _ = tx.send(update("pending"));
    let result = (|| {
        ensure_active(state)?;
        let spec = tools::find(routed.name).context("Tool is unavailable in this turn")?;
        tools::validate(&(spec.schema)(), &routed.args, "arguments").map_err(anyhow::Error::msg)?;
        crate::direct::binding::authorize(state)?;
        let _ = tx.send(update("in_progress"));
        connector_call(scope, conn, routed, state)
    })()
    .map(|value| safe_tool_output(value, secret));
    let mut finished = display::finished(routed, &result, true, secret);
    display::observe(routed, &result, &scope.cwd, secret, state, &mut finished);
    let _ = tx.send(intent.decorate(finished));
    result.map(|value| spill_if_oversized(value, routed.id, &scope.cwd, trusted))
}
