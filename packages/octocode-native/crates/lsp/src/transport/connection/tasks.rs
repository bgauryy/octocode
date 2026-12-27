//! The connection's two tasks: the single writer that owns the server's stdin
//! and the reader that owns stdout and routes every inbound message.

use super::super::codec::{Frame, OFF_REACTOR_FRAME_BYTES, encode_frame, read_frame};
use super::super::progress::{HealthLevel, ProgressTracker, ServerHealth};
use super::super::server_requests::{
    ClientRequestContext, client_response_for, declined_build_import,
};
use super::notify_stall_ms;
use super::shared::{FailOnExit, Outbound, Shared, stalled_write};
use octocode_engine::error::{Error, RpcError};
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::time::Duration;

/// Why a frame's write did not complete.
enum WriteFault {
    /// The pipe refused the write.
    Failed(std::io::Error),
    /// The server read nothing of the frame for its whole stall window.
    Stalled,
}

pub(super) async fn write_loop<W>(
    mut writer: W,
    mut frames: mpsc::Receiver<Outbound>,
    mut exit: FailOnExit,
) where
    W: AsyncWrite + Unpin,
{
    while let Some(outbound) = frames.recv().await {
        let write = write_progressing(&mut writer, &outbound, &exit.shared);
        let (result, broken) = match write.await {
            Ok(()) => (Ok(()), None),
            Err(WriteFault::Failed(error)) => {
                let reason = format!("JSON-RPC connection write failed: {error}");
                (Err(Error::connection_closed(reason.clone())), Some(reason))
            }
            Err(WriteFault::Stalled) => {
                // Possibly a partial frame on the wire: the stream is unusable.
                let reason = stalled_write(outbound.stall);
                (Err(Error::timeout(reason.clone())), Some(reason))
            }
        };
        if let Some(written) = outbound.written {
            let _ = written.send(result);
        }
        if let Some(reason) = broken {
            exit.reason = reason;
            // Fail the connection before the queue closes, so a caller
            // waiting for queue space reads why.
            drop(exit);
            return;
        }
    }
}

/// Writes the frame whole and flushes it, failing only when the server
/// stops reading: each write and the flush may wait up to the frame's stall
/// window for the pipe to take anything, and every byte it takes starts the
/// window again (and counts in [`Shared::written_bytes`]). A server that
/// reads slowly but steadily is never cut, however large the frame.
async fn write_progressing<W>(
    writer: &mut W,
    outbound: &Outbound,
    shared: &Shared,
) -> std::result::Result<(), WriteFault>
where
    W: AsyncWrite + Unpin,
{
    let (stall, clock) = (outbound.stall, &shared.clock);
    let mut rest = outbound.frame.as_slice();
    while !rest.is_empty() {
        match clock.timeout(stall, writer.write(rest)).await {
            Ok(Ok(0)) => {
                return Err(WriteFault::Failed(std::io::ErrorKind::WriteZero.into()));
            }
            Ok(Ok(taken)) => {
                rest = rest.get(taken..).unwrap_or_default();
                shared
                    .written_bytes
                    .fetch_add(taken as u64, Ordering::AcqRel);
            }
            Ok(Err(error)) => return Err(WriteFault::Failed(error)),
            Err(_) => return Err(WriteFault::Stalled),
        }
    }
    match clock.timeout(stall, writer.flush()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(WriteFault::Failed(error)),
        Err(_) => Err(WriteFault::Stalled),
    }
}

/// Lightweight inbound JSON-RPC envelope: avoids allocating a top-level
/// `serde_json::Map` (`IndexMap`) and skips `"jsonrpc"`, unknown fields, and
/// `params` of noisy ignored notifications (`window/logMessage`, `$/logTrace`,
/// `telemetry/event`, `window/showMessage`) when `method` precedes `params`.
struct InboundFrame {
    method: Option<String>,
    id: Option<Value>,
    params: Option<Value>,
    result: Option<Value>,
    error: Option<Value>,
}

fn is_ignored_notification_method(method: &str) -> bool {
    matches!(
        method,
        "window/logMessage" | "window/showMessage" | "telemetry/event" | "$/logTrace"
    )
}

impl<'de> serde::Deserialize<'de> for InboundFrame {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct FrameVisitor;

        struct KeyStr<'de>(std::borrow::Cow<'de, str>);

        impl<'de> serde::Deserialize<'de> for KeyStr<'de> {
            fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                struct KeyVisitor;
                impl<'de> Visitor<'de> for KeyVisitor {
                    type Value = KeyStr<'de>;
                    fn expecting(
                        &self,
                        formatter: &mut std::fmt::Formatter<'_>,
                    ) -> std::fmt::Result {
                        formatter.write_str("a JSON object key")
                    }
                    fn visit_borrowed_str<E: serde::de::Error>(
                        self,
                        v: &'de str,
                    ) -> std::result::Result<Self::Value, E> {
                        Ok(KeyStr(std::borrow::Cow::Borrowed(v)))
                    }
                    fn visit_str<E: serde::de::Error>(
                        self,
                        v: &str,
                    ) -> std::result::Result<Self::Value, E> {
                        Ok(KeyStr(std::borrow::Cow::Owned(v.to_owned())))
                    }
                    fn visit_string<E: serde::de::Error>(
                        self,
                        v: String,
                    ) -> std::result::Result<Self::Value, E> {
                        Ok(KeyStr(std::borrow::Cow::Owned(v)))
                    }
                }
                deserializer.deserialize_str(KeyVisitor)
            }
        }

        impl<'de> Visitor<'de> for FrameVisitor {
            type Value = InboundFrame;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON-RPC message object")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut method: Option<String> = None;
                let mut id: Option<Value> = None;
                let mut params: Option<Value> = None;
                let mut result: Option<Value> = None;
                let mut error: Option<Value> = None;

                while let Some(KeyStr(key)) = map.next_key::<KeyStr<'de>>()? {
                    match key.as_ref() {
                        "method" => {
                            let val: Value = map.next_value()?;
                            if let Value::String(s) = val {
                                method = Some(s);
                            }
                        }
                        "id" => {
                            id = Some(map.next_value()?);
                        }
                        "params" => {
                            if id.is_none()
                                && method
                                    .as_deref()
                                    .is_some_and(is_ignored_notification_method)
                            {
                                let _ = map.next_value::<IgnoredAny>()?;
                            } else {
                                params = Some(map.next_value()?);
                            }
                        }
                        "result" => {
                            result = Some(map.next_value()?);
                        }
                        "error" => {
                            error = Some(map.next_value()?);
                        }
                        _ => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }

                Ok(InboundFrame {
                    method,
                    id,
                    params,
                    result,
                    error,
                })
            }
        }

        deserializer.deserialize_map(FrameVisitor)
    }
}

pub(super) async fn read_loop<R>(
    reader: R,
    mut exit: FailOnExit,
    context: ClientRequestContext,
    progress: Arc<ProgressTracker>,
) where
    R: AsyncRead + Unpin,
{
    let shared = Arc::clone(&exit.shared);
    let mut reader = BufReader::new(reader);
    loop {
        let body = match read_frame(&mut reader).await {
            Ok(Frame::Body(body)) => body,
            Ok(Frame::Empty) => continue,
            Ok(Frame::Eof) => {
                "LSP connection closed: the language server closed its output (it exited or closed stdout)"
                    .clone_into(&mut exit.reason);
                return;
            }
            Err(error) => {
                exit.reason = error.0;
                return;
            }
        };
        // The loop waits for each parse, so frames are dispatched in the
        // order the server wrote them wherever they are parsed.
        let parsed = if body.len() >= OFF_REACTOR_FRAME_BYTES {
            tokio::task::spawn_blocking(move || serde_json::from_slice::<InboundFrame>(&body).ok())
                .await
                .ok()
                .flatten()
        } else {
            serde_json::from_slice::<InboundFrame>(&body).ok()
        };
        let Some(message) = parsed else {
            shared.unparseable_frames.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        if let Err(reason) = dispatch(message, &shared, &context, &progress).await {
            exit.reason = reason;
            return;
        }
    }
}

/// One jdtls report on loading the project.
enum ProjectLoad {
    /// It could not import a project, or reported an `Error` status.
    Failed(ServerHealth),
    /// Its project status is `OK` again.
    Recovered,
}

impl ProjectLoad {
    /// The server's health this report leaves.
    fn health(self) -> Option<ServerHealth> {
        match self {
            Self::Failed(health) => Some(health),
            Self::Recovered => None,
        }
    }
}

/// What jdtls says about loading the project: [`ProjectLoad::Failed`] when
/// it could not import a project (scoped to that project's directory; a
/// `language/eventNotification` naming the project and why, sent when
/// Buildship cannot run its Gradle with this JDK) or reports an `Error`
/// status; [`ProjectLoad::Recovered`] when its project status is `OK` again;
/// `None` for anything else, which leaves the last report standing (a
/// `WARNING` project status follows the failed import and says nothing new).
fn project_load_report(method: &str, params: Option<&Value>) -> Option<ProjectLoad> {
    let params = params?;
    let text = |field: &str| params.get(field).and_then(Value::as_str);
    if method == "language/eventNotification" {
        let data = params.get("data")?;
        let message = data.get("message").and_then(Value::as_str)?;
        let project = data.get("projectUri").and_then(Value::as_str)?;
        let project = crate::uri::uri_to_path(project).unwrap_or_else(|_| project.to_owned());
        return Some(ProjectLoad::Failed(ServerHealth {
            level: HealthLevel::Error,
            message: Some(format!(
                "The server could not import the project at {project}: {message} Its answers for that project may be empty or incomplete."
            )),
            project: Some(project),
        }));
    }
    match (text("type")?, text("message")) {
        ("ProjectStatus", Some("OK")) => Some(ProjectLoad::Recovered),
        ("Error", message) => Some(ProjectLoad::Failed(ServerHealth {
            level: HealthLevel::Error,
            message: message.map(str::to_owned),
            project: None,
        })),
        _ => None,
    }
}

/// Routes one inbound message. `Err` carries a fatal reason.
async fn dispatch(
    message: InboundFrame,
    shared: &Shared,
    context: &ClientRequestContext,
    progress: &ProgressTracker,
) -> std::result::Result<(), String> {
    progress.on_message();
    if let Some(method) = message.method {
        let params = message.params;
        match (message.id, method.as_str()) {
            (Some(id), _) => {
                note_watch_registration(&method, params.as_ref(), shared);
                if let Some(cost) = declined_build_import(&method, params.as_ref()) {
                    progress.set_health(Some(ServerHealth {
                        level: HealthLevel::Warning,
                        message: Some(cost.to_owned()),
                        project: None,
                    }));
                }
                let reply = client_response_for(&method, params.as_ref(), context).into_message(id);
                let frame = encode_frame(&reply).map_err(|error| error.reason)?;
                let stall = Duration::from_millis(notify_stall_ms(frame.len()));
                let queued = Outbound {
                    frame,
                    stall,
                    written: None,
                };
                // Waits for queue space only while the server reads the
                // frames ahead.
                match shared
                    .while_reading(stall, shared.outbound.send(queued))
                    .await
                {
                    Some(Ok(())) => {}
                    Some(Err(_)) => return Err("JSON-RPC writer stopped".to_owned()),
                    None => {
                        return Err(format!(
                            "LSP server stopped reading replies (reply to {method} could not be queued)"
                        ));
                    }
                }
            }
            (None, "$/progress") => {
                if let Some(params) = params {
                    handle_progress(params, shared, progress).await;
                }
            }
            (None, "experimental/serverStatus") => {
                let field = |name| params.as_ref().and_then(|params| params.get(name));
                // Before the end of a load is seen: a waiter it wakes reads this.
                if let Some(level) = field("health").and_then(Value::as_str) {
                    let message = field("message").and_then(Value::as_str);
                    progress.on_server_health(level, message);
                }
                if let Some(quiescent) = field("quiescent").and_then(Value::as_bool) {
                    let message = field("message").and_then(Value::as_str);
                    progress.on_server_status(quiescent, message).await;
                }
            }
            (None, "language/eventNotification" | "language/status") => {
                if let Some(report) = project_load_report(&method, params.as_ref()) {
                    progress.set_health(report.health());
                }
            }
            (None, "textDocument/publishDiagnostics") => {
                if let Some(params) = params {
                    shared
                        .push_diagnostics
                        .record_at(params, shared.clock.now());
                }
            }
            (None, _) => {}
        }
        return Ok(());
    }
    let Some(id) = message.id.as_ref().and_then(parse_response_id) else {
        return Ok(());
    };
    let result = match message.error {
        Some(error) => Err(Error::rpc(RpcError::from_value(error))),
        None => Ok(message.result.unwrap_or(Value::Null)),
    };
    if let Some(sender) = shared.take_pending(id) {
        // The server answered a live request: it is slow at worst, not wedged.
        shared.consecutive_timeouts.store(0, Ordering::Release);
        let _ = sender.send(result);
    }
    Ok(())
}

/// Matches a response `id` back to a pending request key. We send integer ids,
/// but JSON-RPC permits string ids and some servers echo a stringified integer.
fn parse_response_id(id: &Value) -> Option<u64> {
    id.as_u64()
        .or_else(|| id.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

async fn handle_progress(mut params: Value, shared: &Shared, progress: &ProgressTracker) {
    let token = params.get("token").and_then(|token| {
        token
            .as_str()
            .map(str::to_owned)
            .or_else(|| token.as_u64().map(|n| n.to_string()))
    });
    let Some(token) = token else {
        return;
    };
    // Our partial-result tokens carry result chunks (which may themselves have
    // a `kind` field, e.g. a diagnostic report); every other token is
    // work-done progress.
    if shared.partial_results.is_tracking(&token) {
        if let Some(value) = params.get_mut("value").map(Value::take) {
            shared.partial_results.record(&token, value);
        }
        return;
    }
    if let Some(value) = params.get("value") {
        progress.on_progress(token, value).await;
    }
}

/// Record the server's `workspace/didChangeWatchedFiles` registrations by
/// id: while any is live the client sends file events for files the server
/// has not opened (see `NativeLspClient::sync_watched_files`). A server may
/// hold several and drop one (`client/unregisterCapability` names its id;
/// the field is spelled `unregisterations` in the protocol).
fn note_watch_registration(method: &str, params: Option<&Value>, shared: &Shared) {
    const WATCHED_FILES: &str = "workspace/didChangeWatchedFiles";
    let (key, registers) = match method {
        "client/registerCapability" => ("registrations", true),
        "client/unregisterCapability" => ("unregisterations", false),
        _ => return,
    };
    let ids = params
        .and_then(|params| params.get(key))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.get("method").and_then(Value::as_str) == Some(WATCHED_FILES))
        .map(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        });
    let mut watches = shared
        .file_watches
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for id in ids {
        if registers {
            watches.insert(id);
        } else {
            watches.remove(&id);
        }
    }
}
