//! Live cumulative usage of the running turn, subagents included, as the ephemeral
//! `_tinyeditor/turn_usage` session update.
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::State;

/// The fewest milliseconds between two live usage frames sent while a call runs.
pub(super) const MIN_GAP: Duration = Duration::from_secs(1);

/// The turn's usage so far: its own requests plus every running subagent's.
pub(in crate::agent) fn frame(state: &Mutex<State>, model: &str) -> Value {
    let state = state.lock().expect("turn state mutex");
    let mut usage = state.cache.clone();
    for worker in &state.swarm_workers {
        usage.merge(&worker.lock().expect("worker state mutex").cache);
    }
    let elapsed = state.started.map_or(0, |at| {
        u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
    });
    json!({
        "sessionUpdate": crate::acp::TURN_USAGE_UPDATE,
        "model": model,
        "elapsedMs": elapsed,
        "modelRequests": usage.responses.unwrap_or(0),
        "inputTokens": usage.exact(usage.input),
        "outputTokens": usage.exact(usage.output),
        "cacheReadTokens": usage.exact(usage.cache_read),
        "cacheWriteTokens": usage.exact(usage.cache_write),
        "activeSubagents": state.swarm_workers.len(),
        "contextUsed": state.cache.last_prompt,
        "contextSize": state.cache.context.map(|c| c.size),
    })
}

/// After a model request: the window gauge is the request's prompt against the input-token
/// limit the provider's catalog states, and no gauge size when the catalog states none.
pub(in crate::agent) fn gauge(request: &super::Request, state: &Mutex<State>) {
    let used = state.lock().expect("turn state mutex").cache.last_prompt;
    let size =
        used.and_then(|_| crate::agent::providers::discover::input_token_limit(request, state));
    let mut st = state.lock().expect("turn state mutex");
    st.cache.context = st
        .cache
        .last_prompt
        .zip(size)
        .map(|(used, size)| crate::usage::ContextWindow { used, size });
}

/// Sends a frame when at least [`MIN_GAP`] passed since `last` (or always, when `force`).
pub(super) fn tick(
    update: &mut super::HostUpdate,
    state: &Mutex<State>,
    model: &str,
    last: &mut Option<Instant>,
    force: bool,
) {
    if force || last.is_none_or(|at| at.elapsed() >= MIN_GAP) {
        let _ = update(frame(state, model));
        *last = Some(Instant::now());
    }
}
