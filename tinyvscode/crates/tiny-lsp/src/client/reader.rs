//! The reader thread: answers go to whoever waits for them, problems to the callback, and
//! the server's own requests to the writer thread.

use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::server_requests::reply_to;
use super::transport::{Frame, MAX_MESSAGE_BYTES, Outbox, read_frame};
use super::{Diagnostic, OnDiagnostics, OnExit, OnRefresh, Severity, path_of};
use crate::features;

/// A raw answer: the `result`, or the error's message.
pub(super) type Answer = Result<Value, String>;

/// Who gets a request's answer: a caller blocked on a channel, or a callback the reader
/// thread runs.
pub(super) enum Waiter {
    Channel(Sender<Answer>),
    Callback(Box<dyn FnOnce(Answer) + Send>),
}

impl Waiter {
    fn answer(self, answer: Answer) {
        match self {
            // Nobody waits any more after a timeout.
            Waiter::Channel(sender) => {
                let _ = sender.send(answer);
            }
            Waiter::Callback(on) => on(answer),
        }
    }
}

/// What waits on a live connection: the requests waiting for an answer, by id, and the
/// callbacks to run when the connection ends.
#[derive(Default)]
pub(super) struct Live {
    pub(super) requests: HashMap<u64, Waiter>,
    pub(super) events: Option<super::OnServerEvent>,
    pub(super) exits: Vec<OnExit>,
    pub(super) inlay_refreshes: Vec<OnRefresh>,
}

/// The connection's waiters; `None` once it has ended, so a new request fails at once
/// instead of waiting for an answer nobody will read, and a new exit callback runs at once.
pub(super) type Pending = Arc<Mutex<Option<Live>>>;
/// Latest raw diagnostic JSON objects per file, sent in `codeAction` `context.diagnostics`.
pub(super) type RawDiagnostics = Arc<Mutex<HashMap<PathBuf, Vec<Value>>>>;

const MAX_RAW_DIAGNOSTICS_PER_FILE: usize = 64;

/// What a callback gets for each request still waiting when the server ends.
pub(super) const STOPPED: &str = "the language server stopped";

/// The file, document version and problems of a `publishDiagnostics`. A version that is
/// not a 32-bit integer is read as absent.
pub(super) fn diagnostics_of(params: &Value) -> Option<(PathBuf, Option<i32>, Vec<Diagnostic>)> {
    let path = path_of(params.get("uri")?.as_str()?)?;
    let version = params
        .get("version")
        .and_then(Value::as_i64)
        .and_then(|version| i32::try_from(version).ok());
    let list = params.get("diagnostics")?.as_array()?;
    let diagnostics = list
        .iter()
        .filter_map(|item| {
            let range = item.get("range")?;
            let start = features::position(range.get("start")?)?;
            // A range without a usable end is read as empty.
            let end = range
                .get("end")
                .and_then(features::position)
                .unwrap_or(start);
            Some(Diagnostic {
                line: start.line.saturating_add(1),
                column: start.character.saturating_add(1),
                end_line: end.line.saturating_add(1),
                end_column: end.character.saturating_add(1),
                // A server may leave the severity out; the protocol then lets the client
                // choose, and an unmarked problem is best not hidden.
                severity: match item.get("severity").and_then(Value::as_u64) {
                    Some(2) => Severity::Warning,
                    Some(3) => Severity::Information,
                    Some(4) => Severity::Hint,
                    _ => Severity::Error,
                },
                message: item.get("message")?.as_str()?.to_owned(),
            })
        })
        .collect();
    Some((path, version, diagnostics))
}

/// The reader thread: answers to our requests go to whoever waits for them, diagnostics to
/// the callback, and a request from the server gets the answer [`reply_to`] gives.
/// When the output ends the connection [`end`]s.
///
/// Replies go to `replies` (the writer thread's queue), never straight to the server's
/// input: a server that asks something and then fills its output before reading on would
/// otherwise wait for this thread while this thread waited for the input.
pub(super) fn read_loop(
    stdout: impl Read,
    replies: &Outbox,
    pending: &Pending,
    workspace_folders: &[Value],
    raw_diagnostics: &RawDiagnostics,
    on_diagnostics: &OnDiagnostics,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        let message = match read_frame(&mut reader, MAX_MESSAGE_BYTES) {
            Frame::Message(message) => message,
            Frame::Skipped => continue,
            Frame::End => break,
        };
        let id = message.get("id");
        if let Some(method) = message.get("method").and_then(Value::as_str)
            && super::events::deliver(pending, replies, method, message.get("params"), id)
        {
            continue;
        }
        let method = message.get("method").and_then(Value::as_str);
        match (id, method) {
            (Some(id), None) => {
                // Taken out under the lock and answered after it is released, so a callback
                // never runs while the map is locked.
                let waiting = id
                    .as_u64()
                    .and_then(|id| pending.lock().ok()?.as_mut()?.requests.remove(&id));
                if let Some(waiting) = waiting {
                    let answer = match message.get("error") {
                        Some(error) => Err(error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("the language server reported an error")
                            .to_owned()),
                        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    waiting.answer(answer);
                }
            }
            // A `null` id is no id: the message is a notification and gets no answer.
            (Some(id), Some(method)) if !id.is_null() => {
                let _ = replies.send(&reply_to(
                    id,
                    method,
                    message.get("params"),
                    workspace_folders,
                ));
                if method == "workspace/inlayHint/refresh" {
                    let hooks: Vec<OnRefresh> = pending
                        .lock()
                        .ok()
                        .and_then(|mut g| Some(g.as_mut()?.inlay_refreshes.clone()))
                        .unwrap_or_default();
                    for hook in hooks {
                        hook();
                    }
                }
            }
            (None, Some("textDocument/publishDiagnostics")) => {
                let params = message.get("params");
                if let Some((path, version, diagnostics)) = params.and_then(diagnostics_of) {
                    if let Ok(mut guard) = raw_diagnostics.lock() {
                        let raw_list = params
                            .and_then(|p| p.get("diagnostics"))
                            .and_then(Value::as_array);
                        match raw_list {
                            Some(items) if !items.is_empty() => {
                                guard.insert(
                                    path.clone(),
                                    items
                                        .iter()
                                        .take(MAX_RAW_DIAGNOSTICS_PER_FILE)
                                        .cloned()
                                        .collect(),
                                );
                            }
                            _ => {
                                guard.remove(&path);
                            }
                        }
                    }
                    on_diagnostics(path, version, diagnostics);
                }
            }
            _ => {}
        }
    }
    // Nothing more can be read: the server counts as exited (even if its process runs on).
    end(pending);
}

/// Ends the connection, once: new requests fail at once, a blocked caller sees its channel
/// close, each callback still waiting is told [`STOPPED`], then each exit callback runs.
/// Called by the reader when the output ends and by the writer when the input fails; the
/// second call finds nothing left.
pub(super) fn end(pending: &Pending) {
    // A poisoned lock still holds the waiters: they are told all the same.
    let left = match pending.lock() {
        Ok(mut pending) => pending.take(),
        Err(poisoned) => poisoned.into_inner().take(),
    }
    .unwrap_or_default();
    for (_, waiting) in left.requests {
        if let Waiter::Callback(on) = waiting {
            on(Err(STOPPED.to_owned()));
        }
    }
    for on_exit in left.exits {
        on_exit();
    }
}
