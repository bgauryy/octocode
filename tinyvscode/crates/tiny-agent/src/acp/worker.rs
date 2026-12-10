//! Background `JSON-RPC` loop for an `ACP` child process: outbound requests, streamed
//! notifications, `fs/*` handlers, and `session/request_permission` replies.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::fs::{serve_fs_read, serve_fs_write};
use super::outbox::Outbox;
use super::terminals::handle_terminal_request;
use super::types::{AcpEvent, FsAccess, parse_permission_request, parse_session_update};
use crate::exec::ExecGovernor;
use crate::rpc::{self, Incoming, METHOD_NOT_FOUND, RpcError, error_response, response};

#[derive(Debug, Clone)]
pub(super) enum PendingKind {
    Initialize,
    Authenticate,
    SessionNew,
    SessionList,
    SetModel {
        session_id: String,
    },
    SetMode {
        session_id: String,
    },
    SetCachePolicy {
        session_id: String,
    },
    Permissions {
        session_id: String,
    },
    Compact {
        session_id: String,
    },
    Steer {
        session_id: String,
        text: String,
    },
    SearchSessions {
        query: String,
    },
    RenameSession {
        session_id: String,
    },
    /// A request whose answer shows elsewhere (a stopped worker's row settles as `stopped`).
    Quiet,
    SessionLoad {
        session_id: String,
    },
    Prompt {
        session_id: String,
        context: Option<crate::usage::ContextWindow>,
    },
}

pub(super) struct Shared {
    /// The way to the agent's stdin. Sends queue and return: see [`Outbox`].
    pub stdin: Option<Outbox>,
    pub next_id: i64,
    pub prompt_capabilities: super::negotiation::PromptCapabilities,
    pub pending: HashMap<i64, PendingKind>,
    pub permissions: HashMap<u64, Value>,
    pub next_perm: u64,
    pub(super) listing: Option<super::listing::Listing>,
    pub stderr_tail: VecDeque<String>,
}

impl Shared {
    pub fn send_request(&mut self, method: &str, params: &Value, kind: PendingKind) -> bool {
        if self.stdin.is_none() {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, kind);
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if !self.send_raw(&msg) {
            self.pending.remove(&id);
            return false;
        }
        true
    }

    pub fn send_raw(&mut self, msg: &Value) -> bool {
        self.stdin.as_ref().is_some_and(|stdin| stdin.send(msg))
    }
}

pub(super) fn read_stderr(stderr: impl std::io::Read, shared: &Arc<Mutex<Shared>>) {
    let reader = BufReader::new(stderr);
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(mut guard) = shared.lock() {
            if guard.stderr_tail.len() >= 12 {
                guard.stderr_tail.pop_front();
            }
            guard.stderr_tail.push_back(trimmed.to_owned());
        }
    }
}

pub(super) fn read_stdout(
    stdout: impl std::io::Read,
    root: &Path,
    shared: &Arc<Mutex<Shared>>,
    fs: &mut dyn FsAccess,
    governor: Option<&ExecGovernor>,
    emit: &(dyn Fn(AcpEvent) + Send + Sync),
) {
    let mut reader = BufReader::new(stdout);
    let real_root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    while let Ok(Some(line)) = rpc::read_line(&mut reader) {
        match rpc::parse(&line) {
            Incoming::Notification { method, params } => {
                if method == "session/update"
                    && let Some(params) = params.as_ref()
                    && !super::usage::record_context(params, shared)
                    && let Some(ev) = parse_session_update(params, &real_root)
                {
                    emit(ev);
                }
            }
            Incoming::Response(body) => handle_response(&body, shared, emit),
            Incoming::Request { id, method, params } => {
                handle_agent_request(
                    id,
                    &method,
                    params.as_ref(),
                    &real_root,
                    shared,
                    fs,
                    governor,
                    emit,
                );
            }
            Incoming::Invalid { id, error } => {
                if let Ok(mut guard) = shared.lock() {
                    let _ = guard.send_raw(&error_response(id, &error));
                }
            }
        }
    }
    let tail = shared
        .lock()
        .ok()
        .filter(|g| !g.stderr_tail.is_empty())
        .map(|g| g.stderr_tail.iter().cloned().collect::<Vec<_>>().join("\n"));
    emit(AcpEvent::Exited(tail));
}

fn handle_response(
    body: &Value,
    shared: &Arc<Mutex<Shared>>,
    emit: &(dyn Fn(AcpEvent) + Send + Sync),
) {
    let Some(id) = body.get("id").and_then(Value::as_i64) else {
        return;
    };
    let kind = shared.lock().ok().and_then(|mut g| g.pending.remove(&id));
    let Some(kind) = kind else {
        return;
    };
    if matches!(kind, PendingKind::SessionList) {
        let event = shared.lock().ok().and_then(|mut g| g.list_page(body));
        if let Some(event) = event {
            emit(event);
        }
        return;
    }
    if matches!(kind, PendingKind::Quiet) {
        return;
    }
    if let Some(err) = body.get("error") {
        handle_response_error(kind, err, emit);
        return;
    }
    let result = body.get("result").unwrap_or(&Value::Null);
    match kind {
        PendingKind::Compact { session_id } => emit(super::compact::receipt(session_id, result)),
        PendingKind::Steer { session_id, text } => emit(AcpEvent::Steered {
            session_id,
            text,
            result: Ok(()),
        }),
        PendingKind::SearchSessions { query } => emit(super::sessions::searched(query, Ok(result))),
        PendingKind::RenameSession { session_id } => {
            emit(super::sessions::renamed(session_id, Ok(result)));
        }
        PendingKind::Permissions { session_id } => emit(AcpEvent::PermissionsUpdated {
            session_id,
            result: Ok(result.clone()),
        }),
        PendingKind::Authenticate => emit(AcpEvent::Authenticated),
        PendingKind::Initialize => {
            let event = shared
                .lock()
                .ok()
                .map(|mut g| super::negotiation::initialize(&mut g, result));
            if let Some(event) = event {
                emit(event);
            }
        }
        PendingKind::SessionNew => {
            if let Some(session_id) = result
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                super::models::session_ready(session_id.to_owned(), result, emit);
            } else {
                emit(AcpEvent::Error(
                    "ACP session/new returned no sessionId".to_owned(),
                ));
            }
        }
        PendingKind::SessionList | PendingKind::Quiet => unreachable!("handled above"),
        PendingKind::SessionLoad { session_id } => {
            super::models::session_ready(session_id, result, emit);
        }
        PendingKind::SetModel { session_id } => emit(
            super::models::update(session_id.clone(), result, true).unwrap_or_else(|| {
                AcpEvent::ModelError {
                    session_id,
                    message: "Agent omitted its updated configuration".to_owned(),
                }
            }),
        ),
        PendingKind::SetMode { session_id } => emit(
            super::models::mode_update(session_id.clone(), result, true).unwrap_or_else(|| {
                AcpEvent::ModelError {
                    session_id,
                    message: "Agent omitted its updated mode configuration".to_owned(),
                }
            }),
        ),
        PendingKind::SetCachePolicy { session_id } => emit(
            super::models::cache_update(session_id.clone(), result, true).unwrap_or_else(|| {
                AcpEvent::ModelError {
                    session_id,
                    message: "Agent omitted its updated cache configuration".to_owned(),
                }
            }),
        ),
        PendingKind::Prompt {
            session_id,
            context,
        } => {
            emit(super::usage::finished(session_id, result, context));
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "single JSON-RPC request router carrying fs, terminal governor, and event emitter"
)]
fn handle_agent_request(
    id: Value,
    method: &str,
    params: Option<&Value>,
    root: &Path,
    shared: &Arc<Mutex<Shared>>,
    fs: &mut dyn FsAccess,
    governor: Option<&ExecGovernor>,
    emit: &(dyn Fn(AcpEvent) + Send + Sync),
) {
    let map = match rpc::params_object(params) {
        Ok(map) => map,
        Err(err) => {
            if let Ok(mut guard) = shared.lock() {
                let _ = guard.send_raw(&error_response(id, &err));
            }
            return;
        }
    };
    match method {
        "session/request_permission" => {
            let req_id = if let Ok(mut guard) = shared.lock() {
                guard.next_perm += 1;
                let req_id = guard.next_perm;
                guard.permissions.insert(req_id, id);
                req_id
            } else {
                return;
            };
            let val = Value::Object(map);
            let (session_id, kind, title, options) = parse_permission_request(&val);
            emit(AcpEvent::PermissionRequest {
                request_id: req_id,
                session_id,
                kind,
                title,
                options,
            });
        }
        "fs/read_text_file" => {
            let reply = serve_fs_read(&map, root, fs);
            send_result(id, reply, shared);
        }
        "fs/write_text_file" => {
            let reply = serve_fs_write(&map, root, fs);
            send_result(id, reply, shared);
        }
        m if m.starts_with("terminal/") => {
            handle_terminal_request(id, m, &map, root, governor, shared);
        }
        other => {
            let err = RpcError::new(METHOD_NOT_FOUND, format!("method not found: {other}"));
            if let Ok(mut guard) = shared.lock() {
                let _ = guard.send_raw(&error_response(id, &err));
            }
        }
    }
}

fn send_result(id: Value, reply: Result<Value, RpcError>, shared: &Arc<Mutex<Shared>>) {
    let msg = match reply {
        Ok(val) => response(id, val),
        Err(err) => error_response(id, &err),
    };
    if let Ok(mut guard) = shared.lock() {
        let _ = guard.send_raw(&msg);
    }
}

fn handle_response_error(kind: PendingKind, err: &Value, emit: &(dyn Fn(AcpEvent) + Send + Sync)) {
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("ACP request failed");
    match kind {
        PendingKind::Compact { session_id } => emit(AcpEvent::ContextCompacted {
            session_id,
            result: Err(msg.to_owned()),
        }),
        PendingKind::Steer { session_id, text } => emit(AcpEvent::Steered {
            session_id,
            text,
            result: Err(msg.to_owned()),
        }),
        PendingKind::SearchSessions { query } => {
            emit(super::sessions::searched(query, Err(msg.to_owned())));
        }
        PendingKind::RenameSession { session_id } => {
            emit(super::sessions::renamed(session_id, Err(msg.to_owned())));
        }
        PendingKind::Permissions { session_id } => emit(AcpEvent::PermissionsUpdated {
            session_id,
            result: Err(msg.to_owned()),
        }),
        PendingKind::SetModel { session_id }
        | PendingKind::SetMode { session_id }
        | PendingKind::SetCachePolicy { session_id } => {
            emit(AcpEvent::ModelError {
                session_id,
                message: msg.to_owned(),
            });
        }
        PendingKind::Authenticate => emit(AcpEvent::AuthenticationRequired(msg.to_owned())),
        PendingKind::SessionNew | PendingKind::SessionLoad { .. } | PendingKind::Prompt { .. }
            if err["code"] == -32000 =>
        {
            emit(AcpEvent::AuthenticationRequired(msg.to_owned()));
        }
        _ => emit(AcpEvent::Error(msg.to_owned())),
    }
}
