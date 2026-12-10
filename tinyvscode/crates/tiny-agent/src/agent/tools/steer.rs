//! Steer messages reach the model at a round boundary of the running turn, in order, as user
//! messages; each is reported to the session so the journal and client place it there too.
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{State, ToolScope, auto_compact::Live};
use crate::direct::{Wire, providers::responses};

/// Turn-thread report that a steer message reached the model (journaled, never forwarded).
pub(in crate::agent) const STEERED: &str = "_tinyeditor/steered";

/// Appends every queued steer message to `body`; returns whether there was any.
pub(super) fn inject(
    scope: &mut ToolScope,
    wire: Wire,
    body: &mut Value,
    state: &Mutex<State>,
) -> bool {
    let texts = std::mem::take(&mut state.lock().expect("turn state mutex").steer);
    for text in &texts {
        let row = if matches!(wire, Wire::GeminiGenerateContent) {
            json!({"role":"user","parts":[{"text":text}]})
        } else {
            json!({"role":"user","content":text})
        };
        if let Some(rows) = body[wire.rows_key()].as_array_mut() {
            rows.push(row);
        }
        let _ = (scope.update)(json!({"sessionUpdate": STEERED, "text": text}));
    }
    !texts.is_empty()
}

/// The model's closing reply as a conversation row, kept when a steer message follows it.
pub(super) fn closing_row(wire: Wire, reply: &Value) -> Value {
    match wire {
        Wire::OpenAiChat => {
            json!({"role":"assistant","content":reply["choices"][0]["message"]["content"]})
        }
        Wire::OpenAiResponses => responses::assistant_row(reply),
        Wire::AnthropicMessages { .. } => json!({"role":"assistant","content":reply["content"]}),
        Wire::GeminiGenerateContent => {
            json!({"role":"model","parts":reply["candidates"][0]["content"]["parts"]})
        }
    }
}

/// The user steered while the model answered: keep the reply (shown, journaled, in context),
/// then give the model the steer messages so the same turn continues. The reply was produced
/// against the live body as it is now, so it keeps its thinking there; the journal keeps it only
/// while it still reproduces that body.
pub(super) fn resume(
    scope: &mut ToolScope,
    (wire, reply, text): (Wire, &Value, &str),
    (writer, exchange): (Option<&crate::direct::RoundWriter>, &mut Vec<Value>),
    live: &mut Live<'_>,
    state: &Mutex<State>,
) -> anyhow::Result<()> {
    let row = closing_row(wire, reply);
    if !text.is_empty() {
        (scope.update)(
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
        )?;
    }
    let journaled = live.prefix.journal_row(wire, row.clone());
    match writer {
        Some(writer) => writer(vec![journaled], true)?,
        None => exchange.push(journaled),
    }
    if let Some(rows) = live.body[wire.rows_key()].as_array_mut() {
        rows.push(row);
    }
    inject(scope, wire, live.body, state);
    Ok(())
}

/// Whether a steer message waits for the model.
pub(super) fn pending(state: &Mutex<State>) -> bool {
    !state.lock().expect("turn state mutex").steer.is_empty()
}
