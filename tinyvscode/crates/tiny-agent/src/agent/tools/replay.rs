//! The turn's side of preserved thinking across turns ([`thinking_cut`]): before the first
//! request it drops the thinking that the change since the session's previous request made
//! stale; a refused replay is sent once more without the refused thinking; both cuts go to the
//! journal so they are paid once. Every request sent is recorded for the next turn to compare.
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{Value, json};

use super::{Request, State, ToolScope, auto_compact::Live, transport};
use crate::direct::{
    compact::Prefix,
    context::{thinking, thinking_cut},
};

/// Before the turn's first request: the thinking replayed after the first row that differs from
/// the session's previous request goes, here and in the journal.
pub(super) fn cut_since_previous(
    scope: &mut ToolScope,
    request: &Request,
    (body, prefix): (&mut Value, &mut Prefix),
    state: &Mutex<State>,
) {
    let Some(previous) = &request.options.previous else {
        return;
    };
    let cut = thinking_cut::cut_stale(request.wire, body, previous);
    if !cut.is_empty() && !journal_cut(scope, state, &cut) {
        prefix.diverge_journal();
    }
}

/// Sends the body and records it for the next turn. When the API refuses a replayed thinking
/// block, sends it once more without that block and the thinking after it (kept out for the
/// rest of the turn and in the journal), and says so; a second refusal is the turn's error.
pub(super) fn send(
    scope: &mut ToolScope,
    request: &Request,
    live: &mut Live<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    let rows_key = request.wire.rows_key();
    let before = thinking_cut::ids(
        live.body[rows_key]
            .as_array()
            .map_or(&[][..], Vec::as_slice),
    );
    let reply = match transport::send_tool_step(request, live.body, state) {
        Err(err) if thinking::drop_refused(request.wire, live.body, &err) => {
            let after = live.body[rows_key]
                .as_array()
                .map_or(&[][..], Vec::as_slice);
            let cut = thinking_cut::removed(&before, after);
            if !journal_cut(scope, state, &cut) {
                live.prefix.diverge_journal();
            }
            thinking::announce_dropped(state);
            transport::send_tool_step(request, live.body, state)
        }
        other => other,
    }?;
    state.lock().expect("turn state mutex").sent =
        thinking_cut::Sent::of(request.wire, live.body).map(Arc::new);
    Ok(reply)
}

/// Asks the session to drop `cut` from the journal; whether it did.
fn journal_cut(scope: &mut ToolScope, state: &Mutex<State>, cut: &[String]) -> bool {
    (scope.host_request)(thinking_cut::METHOD, json!({ "blocks": cut }), state).is_ok()
}
