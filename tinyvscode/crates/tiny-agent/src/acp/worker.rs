//! Background `JSON-RPC` loop for an `ACP` child process: outbound requests, streamed
//! notifications, `fs/*` handlers, and `session/request_permission` replies.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::ChildStdin;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use super::terminals::handle_terminal_request;
use super::types::{
    AcpEvent, FsAccess, parse_capabilities, parse_permission_request, parse_session_update,
    relativize,
};
use crate::exec::ExecGovernor;
use crate::paths::check_relative;
use crate::rpc::{
    self, INVALID_PARAMS, Incoming, METHOD_NOT_FOUND, RpcError, error_response, response,
};

#[derive(Debug, Clone)]
pub(super) enum PendingKind {
    Initialize,
    Authenticate,
    SessionNew,
    SessionList,
    SetModel { session_id: String },
    Compact { session_id: String },
    SessionLoad { session_id: String },
    Prompt { session_id: String },
}

pub(super) struct Shared {
    pub stdin: Option<ChildStdin>,
    pub next_id: i64,
    pub pending: HashMap<i64, PendingKind>,
    pub permissions: HashMap<u64, Value>,
    pub next_perm: u64,
    pub(super) listing: Option<super::listing::Listing>,
    pub stderr_tail: VecDeque<String>,
}

impl Shared {
    pub fn send_request(&mut self, method: &str, params: &Value, kind: PendingKind) -> bool {
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, kind);
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if rpc::write_message(stdin, &msg).is_err() {
            self.pending.remove(&id);
            return false;
        }
        true
    }

    pub fn send_raw(&mut self, msg: &Value) -> bool {
        self.stdin
            .as_mut()
            .is_some_and(|stdin| rpc::write_message(stdin, msg).is_ok())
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
    if let Some(err) = body.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("ACP request failed");
        if let PendingKind::Compact { session_id } = kind {
            emit(AcpEvent::ContextCompacted {
                session_id,
                result: Err(msg.to_owned()),
            });
            return;
        }
        if let PendingKind::SetModel { session_id } = kind {
            emit(AcpEvent::ModelError {
                session_id,
                message: msg.to_owned(),
            });
            return;
        }
        if matches!(kind, PendingKind::Authenticate)
            || (err["code"] == -32000
                && matches!(
                    kind,
                    PendingKind::SessionNew
                        | PendingKind::SessionLoad { .. }
                        | PendingKind::Prompt { .. }
                ))
        {
            emit(AcpEvent::AuthenticationRequired(msg.to_owned()));
        } else {
            emit(AcpEvent::Error(msg.to_owned()));
        }
        return;
    }
    let result = body.get("result").unwrap_or(&Value::Null);
    match kind {
        PendingKind::Compact { session_id } => emit(super::compact::receipt(session_id, result)),
        PendingKind::Authenticate => emit(AcpEvent::Authenticated),
        PendingKind::Initialize => emit(AcpEvent::Initialized(parse_capabilities(result))),
        PendingKind::SessionNew => {
            if let Some(session_id) = result
                .get("sessionId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                session_ready(session_id.to_owned(), result, emit);
            } else {
                emit(AcpEvent::Error(
                    "ACP session/new returned no sessionId".to_owned(),
                ));
            }
        }
        PendingKind::SessionList => unreachable!("handled above"),
        PendingKind::SessionLoad { session_id } => {
            session_ready(session_id, result, emit);
        }
        PendingKind::SetModel { session_id } => emit(
            super::models::update(session_id.clone(), result, true).unwrap_or_else(|| {
                AcpEvent::ModelError {
                    session_id,
                    message: "Agent omitted its updated configuration".to_owned(),
                }
            }),
        ),
        PendingKind::Prompt { session_id } => {
            let stop_reason = result
                .get("stopReason")
                .and_then(Value::as_str)
                .unwrap_or("end_turn")
                .to_owned();
            let report = &result["_meta"]["tinyeditor/cacheUsage"];
            let cache_read = report["reportedReadTokens"].as_u64().and_then(|tokens| {
                let reports = report["readReports"].as_u64()?;
                let responses = report["responses"].as_u64()?;
                (reports > 0 && reports <= responses).then_some((tokens, reports, responses))
            });
            emit(AcpEvent::TurnFinished {
                cache_read,
                session_id,
                stop_reason,
            });
        }
    }
}

/// Publish the initial catalog, including a confirmed absence, for each new or restored chat.
fn session_ready(session_id: String, result: &Value, emit: &(dyn Fn(AcpEvent) + Send + Sync)) {
    emit(AcpEvent::SessionReady {
        session_id: session_id.clone(),
    });
    emit(
        super::models::update(session_id.clone(), result, false).unwrap_or(AcpEvent::Models {
            session_id,
            options: None,
            ack: false,
        }),
    );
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
            let (session_id, title, options) = parse_permission_request(&val);
            emit(AcpEvent::PermissionRequest {
                request_id: req_id,
                session_id,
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

fn checked_rel_path(map: &Map<String, Value>, root: &Path) -> Result<String, RpcError> {
    let raw = map
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`path` must be a non-empty string"))?;
    let rel = relativize(raw, root);
    check_relative(&rel).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(rel)
}

fn serve_fs_read(
    map: &Map<String, Value>,
    root: &Path,
    fs: &mut dyn FsAccess,
) -> Result<Value, RpcError> {
    let rel = checked_rel_path(map, root)?;
    let line = map
        .get("line")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let limit = map
        .get("limit")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let content = fs
        .read_text_file(&rel, line, limit)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({ "content": content }))
}

fn serve_fs_write(
    map: &Map<String, Value>,
    root: &Path,
    fs: &mut dyn FsAccess,
) -> Result<Value, RpcError> {
    let rel = checked_rel_path(map, root)?;
    let content = map
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`content` must be a string"))?;
    fs.write_text_file(&rel, content)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({}))
}

/// Splits a command line (`claude-agent-acp --flag "two words"`) into program and arguments.
pub(super) fn split_command(line: &str) -> Option<(String, Vec<String>)> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None | Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    let mut iter = parts.into_iter();
    let program = iter.next()?;
    Some((program, iter.collect()))
}
