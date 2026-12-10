//! Tiny Agent's negotiated context checkpoint extension.
use super::{AcpClient, AcpEvent, PendingKind};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

impl AcpClient {
    pub fn compact(&self, session: &str, summary: &str) -> Result<()> {
        ensure!(!summary.trim().is_empty(), "Provide a context summary");
        let params = json!({"sessionId":session,"summary":summary});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/session/compact",
                    &params,
                    PendingKind::Compact {
                        session_id: session.to_owned()
                    }
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    /// Adds `text` to the running turn as a user message at its next round boundary
    /// (agents advertising `tinyeditor/sessionSteer`); answered with [`AcpEvent::Steered`].
    pub fn steer(&self, session: &str, text: &str) -> Result<()> {
        ensure!(!text.trim().is_empty(), "Type a message to steer with");
        let params = json!({"sessionId":session,"text":text});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/steer",
                    &params,
                    PendingKind::Steer {
                        session_id: session.to_owned(),
                        text: text.to_owned(),
                    }
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    /// Stops one worker of the running `swarm` call `tool_call` (agents advertising
    /// `tinyeditor/swarmStop`); its row then settles as `stopped`, the others keep running.
    pub fn stop_swarm_worker(&self, session: &str, tool_call: &str, worker: &str) -> Result<()> {
        let params = json!({"sessionId":session,"toolCallId":tool_call,"workerId":worker});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/swarm/stop",
                    &params,
                    PendingKind::Quiet
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    /// Ends the running turn's pending retry wait now (agents advertising
    /// `tinyeditor/retryNow`); the next `AcpEvent::Retry` or the turn's output follows.
    pub fn retry_now(&self, session: &str) -> Result<()> {
        let params = json!({"sessionId":session});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/retry/now",
                    &params,
                    PendingKind::Quiet
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    /// Forks a loaded session into a new durable `sessionId` sharing its warm KV prefix.
    pub fn fork_session(&self, session: &str) -> Result<()> {
        ensure!(!session.trim().is_empty(), "Provide a sessionId to fork");
        let params = json!({"sessionId": session});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut shared| shared.send_request(
                    "_tinyeditor/session/fork",
                    &params,
                    PendingKind::SessionNew,
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }
}

pub(super) fn receipt(session_id: String, value: &Value) -> AcpEvent {
    let valid = value["sessionId"].as_str() == Some(session_id.as_str());
    let result = match (
        value["compacted"].as_bool(),
        value["beforeBytes"].as_u64(),
        value["afterBytes"].as_u64(),
        value["coveredMessages"].as_u64(),
    ) {
        (Some(compacted), Some(before), Some(after), Some(covered)) if valid => Ok(json!({
            "sessionId":session_id,"compacted":compacted,"beforeBytes":before,"afterBytes":after,"coveredMessages":covered
        })),
        _ => Err("The agent returned an invalid context checkpoint receipt.".to_owned()),
    };
    AcpEvent::ContextCompacted { session_id, result }
}

/// Displayable receipt for a replayed or newly committed context checkpoint.
pub fn checkpoint_label(bytes: Option<(u64, u64)>) -> String {
    bytes.map_or_else(
        || "Earlier conversation context was compacted.".to_owned(),
        |(before, after)| format!("Model context reduced from {before} to {after} bytes."),
    )
}

pub(crate) const CHECKPOINT_UPDATE: &str = "_tinyeditor/context_checkpoint";
/// A provider request is being retried (`attempt` of `maxAttempts`, after `retryInMs`).
pub(crate) const RETRY_UPDATE: &str = "_tinyeditor/retry";
/// Cumulative live usage of the running turn, subagents included.
pub(crate) const TURN_USAGE_UPDATE: &str = "_tinyeditor/turn_usage";
/// Live in-turn compaction state (`status`: `in_progress` → `completed` / `failed`).
pub(crate) const COMPACTION_UPDATE: &str = "_tinyeditor/compaction";
