//! MCP progress: a call whose request carries `_meta.progressToken` runs in
//! a notice scope with a progress listener
//! ([`octocode_io::notice::Scope::with_progress`]), and every line its work
//! reports (a `graphBuild`'s stages and parsed-file counts) is sent to the
//! client as `notifications/progress` under that token, in order, before
//! the call's result.
use super::protocol::{ProgressNotificationParam, ProgressToken};
use serde_json::json;
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Progress lines kept while `peer.notify` is in flight; past it the oldest go.
pub(super) const BACKLOG: usize = 64;

/// Maximum wait after `call` finishes to flush queued progress before leaving a
/// backpressured or deadlocked peer behind.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "bounded post-call progress flush so a stalled MCP stdout pipe cannot block request completion or cancellation"
    )
)]
const DRAIN_BOUND: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Backlog {
    lines: Mutex<VecDeque<String>>,
    raised: tokio::sync::Notify,
}

impl Backlog {
    fn push(&self, line: &str) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() >= BACKLOG {
            lines.pop_front();
        }
        lines.push_back(line.to_owned());
        drop(lines);
        self.raised.notify_one();
    }

    fn take(&self) -> Option<String> {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}

/// Where one call's progress notifications go.
pub(super) trait ProgressPeer {
    fn notify(&self, param: ProgressNotificationParam) -> impl Future<Output = ()> + Send;
}

/// Channel-backed MCP peer that writes NDJSON `notifications/progress` lines.
#[derive(Clone)]
pub(super) struct McpPeer(pub(super) tokio::sync::mpsc::Sender<String>);

impl ProgressPeer for McpPeer {
    async fn notify(&self, param: ProgressNotificationParam) {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": "notifications/progress",
            "params": param,
        });
        if let Ok(line) = serde_json::to_string(&payload) {
            // A client that went away misses the line; the call goes on.
            let _ = self.0.send(line).await;
        }
    }
}

/// Run `call`, relaying the progress it reports to `peer` under `token`
/// (each line one notification, numbered from 1, the line as its message).
/// Without a token the call runs as it is and reports to no one.
pub(super) async fn relayed<T>(
    token: Option<ProgressToken>,
    peer: &impl ProgressPeer,
    call: impl Future<Output = T>,
) -> T {
    let Some(token) = token else {
        return call.await;
    };
    let backlog = Arc::new(Backlog::default());
    let queue = Arc::clone(&backlog);
    let scope = octocode_io::notice::Scope::with_progress(move |line| {
        queue.push(line);
    });
    let mut sent = 0_u32;
    let mut next_notification = |line: String| {
        sent = sent.saturating_add(1);
        let param =
            ProgressNotificationParam::new(token.clone(), f64::from(sent)).with_message(line);
        Box::pin(peer.notify(param))
    };
    let mut in_flight = None;
    let call = scope.run(call);
    tokio::pin!(call);
    let output = loop {
        if in_flight.is_none()
            && let Some(line) = backlog.take()
        {
            in_flight = Some(next_notification(line));
        }
        let has_in_flight = in_flight.is_some();
        tokio::select! {
            biased;
            () = async {
                if let Some(sending) = in_flight.as_mut() {
                    sending.await;
                }
            }, if has_in_flight => {
                in_flight = None;
            }
            output = &mut call => break output,
            () = backlog.raised.notified(), if !has_in_flight => {}
        }
    };
    let flush = async {
        if let Some(sending) = in_flight.take() {
            sending.await;
        }
        while let Some(line) = backlog.take() {
            next_notification(line).await;
        }
    };
    let _ = tokio::time::timeout_at(tokio::time::Instant::now() + DRAIN_BOUND, flush).await;
    output
}

#[cfg(test)]
mod tests;
