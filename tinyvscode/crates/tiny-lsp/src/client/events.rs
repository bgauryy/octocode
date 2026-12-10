//! Non-blocking server notifications and one-shot interactive replies.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::transport::{MAX_MESSAGE_BYTES, Outbox};

pub type OnServerEvent = Arc<dyn Fn(ServerEvent) + Send + Sync>;

pub struct ServerEvent {
    pub method: String,
    pub params: Value,
    pub reply: Option<ServerReply>,
    pub cancel: Option<ProgressCancel>,
}

impl std::fmt::Debug for ServerEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerEvent")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct ProgressCancel {
    token: Value,
    outbox: Outbox,
}
impl ProgressCancel {
    pub fn cancel(self) {
        let _ = self.outbox.send(&json!({"jsonrpc":"2.0","method":"window/workDoneProgress/cancel","params":{"token":self.token}}));
    }
}

/// Dropping an unanswered request sends its safe refusal, including queue overflow.
pub struct ServerReply {
    id: Option<Value>,
    outbox: Outbox,
    fallback: Value,
}

impl ServerReply {
    pub(super) fn new(id: Value, outbox: Outbox, method: &str) -> Self {
        let fallback = match method {
            "workspace/applyEdit" => {
                json!({"applied": false, "failureReason": "Request dismissed or server no longer active"})
            }
            "window/showDocument" => json!({"success": false}),
            _ => Value::Null,
        };
        Self {
            id: Some(id),
            outbox,
            fallback,
        }
    }

    pub fn answer(mut self, result: Value) {
        if let Some(id) = self.id.take() {
            let mut message = json!({"jsonrpc":"2.0", "id":id});
            message["result"] = result;
            let _ = self.outbox.send(&message);
        }
    }
}

impl Drop for ServerReply {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let _ = self
                .outbox
                .send(&json!({"jsonrpc":"2.0", "id":id, "result":self.fallback}));
        }
    }
}

/// A bounded inbox with one UI wake for a burst. Requests dropped on overflow are refused.
#[derive(Clone)]
pub struct EventInbox(Arc<Mutex<Inbox>>);

struct Inbox {
    events: VecDeque<(usize, ServerEvent)>,
    bytes: usize,
    dropped: usize,
}

impl Default for EventInbox {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Inbox {
            events: VecDeque::new(),
            bytes: 0,
            dropped: 0,
        })))
    }
}

impl EventInbox {
    /// True when the caller must wake the UI; one message per pending batch.
    pub fn push(&self, event: ServerEvent) -> bool {
        let size = event.params.to_string().len();
        let mut inbox = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let wake = inbox.events.is_empty() && inbox.dropped == 0;
        // Keep both tiny-message floods and aggregate payload memory bounded.
        if size > MAX_MESSAGE_BYTES / 256
            || inbox.events.len() >= 256
            || inbox.bytes.saturating_add(size) > MAX_MESSAGE_BYTES
        {
            inbox.dropped += 1;
            return wake;
        }
        inbox.bytes += size;
        inbox.events.push_back((size, event));
        wake
    }

    pub fn drain(&self) -> (Vec<ServerEvent>, usize) {
        let mut inbox = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inbox.bytes = 0;
        let dropped = std::mem::take(&mut inbox.dropped);
        (
            inbox.events.drain(..).map(|(_, event)| event).collect(),
            dropped,
        )
    }
}

pub(super) fn deliver(
    pending: &super::reader::Pending,
    outbox: &Outbox,
    method: &str,
    params: Option<&Value>,
    id: Option<&Value>,
) -> bool {
    let handler = pending.lock().ok().and_then(|p| p.as_ref()?.events.clone());
    let Some(handler) = handler else {
        return false;
    };
    let supported = matches!(
        method,
        "window/showMessage"
            | "window/logMessage"
            | "$/progress"
            | "window/showMessageRequest"
            | "workspace/applyEdit"
            | "window/showDocument"
            | "workspace/semanticTokens/refresh"
    );
    if !supported {
        return false;
    }
    let reply = id
        .filter(|id| !id.is_null())
        .map(|id| ServerReply::new(id.clone(), outbox.clone(), method));
    let cancel = (method == "$/progress")
        .then(|| {
            params?.get("token").cloned().map(|token| ProgressCancel {
                token,
                outbox: outbox.clone(),
            })
        })
        .flatten();
    handler(ServerEvent {
        cancel,
        method: method.to_owned(),
        params: params.cloned().unwrap_or(Value::Null),
        reply,
    });
    true
}

#[cfg(test)]
mod tests;
