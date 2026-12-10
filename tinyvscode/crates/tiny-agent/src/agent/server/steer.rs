//! `_tinyeditor/steer`: a user message added to the running turn. The turn thread takes it at
//! the next round boundary, gives it to the model as a user message and reports it back here,
//! where it is journaled in that position and echoed to the client.
use super::{Host, Message, emit_update};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) const METHOD: &str = "_tinyeditor/steer";
/// Ends a pending provider retry backoff of the running turn (or one of its subagents) now.
pub(super) const RETRY_NOW: &str = "_tinyeditor/retry/now";
/// Stops one worker of the running `swarm` call; the call continues with the others.
pub(super) const SWARM_STOP: &str = "_tinyeditor/swarm/stop";
pub(super) use crate::direct::workspace_tools::steer::STEERED;

impl Host {
    pub(super) fn steer(&mut self, sid: &str, p: &Value) -> Result<Value> {
        let text = p["text"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .context("Give the steer message `text`")?;
        ensure!(
            self.secret
                .as_deref()
                .is_none_or(|key| !text.contains(key.as_str())),
            "The steer message contains the provider credential"
        );
        let pending = self
            .sessions
            .get_mut(sid)
            .and_then(|s| s.pending.as_mut())
            .filter(|turn| !turn.cancelled)
            .context("no active turn")?;
        pending
            .turn
            .0
            .lock()
            .expect("turn state mutex")
            .steer
            .push(text.to_owned());
        Ok(json!({"sessionId": sid, "queued": true}))
    }

    /// Skips every pending retry wait of the session's running turn; a no-op otherwise.
    pub(super) fn retry_now(&mut self, sid: &str) -> Value {
        let mut skipped = false;
        if let Some(pending) = self.sessions.get(sid).and_then(|s| s.pending.as_ref()) {
            let state = pending.turn.0.lock().expect("turn state mutex");
            let workers = state.swarm_workers.clone();
            let mut mark = |state: &mut crate::direct::State| {
                if state.retry.pending {
                    state.retry.now = true;
                    skipped = true;
                }
            };
            drop(state);
            mark(&mut pending.turn.0.lock().expect("turn state mutex"));
            for worker in workers {
                mark(&mut worker.lock().expect("worker state mutex"));
            }
        }
        json!({"sessionId": sid, "skipped": skipped})
    }

    pub(super) fn stop_worker(&mut self, sid: &str, p: &Value) -> Result<Value> {
        let call = p["toolCallId"].as_str().context("Expected `toolCallId`")?;
        let worker = p["workerId"].as_str().context("Expected `workerId`")?;
        let pending = self
            .sessions
            .get_mut(sid)
            .and_then(|s| s.pending.as_mut())
            .filter(|turn| !turn.cancelled)
            .context("no active turn")?;
        let stop = match &pending.turn.0.lock().expect("turn state mutex").swarm_stop {
            Some((running, stop)) if running == call => std::sync::Arc::clone(stop),
            _ => anyhow::bail!("No running swarm call `{call}`"),
        };
        stop(worker)?;
        Ok(json!({"sessionId": sid, "toolCallId": call, "workerId": worker, "stopped": true}))
    }

    /// Journals a steer message where the model received it and echoes it as the user's.
    pub(super) fn steered(&mut self, sid: &str, update: &Value) -> Result<()> {
        let Some(text) = update["text"].as_str() else {
            return Ok(());
        };
        if let Some(session) = self.sessions.get_mut(sid) {
            session.history.push(Message::User(text.to_owned()));
            if let Err(error) =
                self.journal
                    .write_turn(sid, &session.cwd, &session.history, &session.model)
            {
                session.history.pop();
                return Err(error.context("Could not save the steer message"));
            }
        }
        emit_update(
            sid,
            &json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":text}}),
        )
    }
}
