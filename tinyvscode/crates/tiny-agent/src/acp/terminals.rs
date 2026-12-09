//! `ACP` v1 `terminal/*` handlers (`terminal/create`, `terminal/output`,
//! `terminal/wait_for_exit`, `terminal/kill`, `terminal/release`) backed by [`ExecGovernor`].

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::worker::Shared;
use crate::exec::{ExecGovernor, ExecSpec, ExitOutcome};
use crate::rpc::{INVALID_PARAMS, RpcError, error_response, response};

const WAIT_MAX: Duration = Duration::from_mins(10);

pub(super) fn handle_terminal_request(
    id: Value,
    method: &str,
    map: &Map<String, Value>,
    real_root: &Path,
    governor: Option<&ExecGovernor>,
    shared: &Arc<Mutex<Shared>>,
) {
    let Some(gov) = governor else {
        let err = RpcError::new(
            INVALID_PARAMS,
            "terminal execution is disabled in restricted mode",
        );
        if let Ok(mut g) = shared.lock() {
            let _ = g.send_raw(&error_response(id, &err));
        }
        return;
    };

    if method == "terminal/wait_for_exit" {
        let Some(tid) = required_terminal_id(map, id.clone(), shared) else {
            return;
        };
        let gov_bg = gov.clone();
        let shared_bg = Arc::clone(shared);
        std::thread::spawn(move || {
            let reply = gov_bg
                .wait_for_exit(&tid, WAIT_MAX)
                .map(|exit| exit_to_json(&exit))
                .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()));
            send_reply(id, reply, &shared_bg);
        });
        return;
    }

    let reply = match method {
        "terminal/create" => serve_create(map, real_root, gov),
        "terminal/output" => serve_output(map, gov),
        "terminal/kill" => serve_kill(map, gov),
        "terminal/release" => serve_release(map, gov),
        _ => Err(RpcError::new(
            INVALID_PARAMS,
            format!("unsupported terminal method `{method}`"),
        )),
    };
    send_reply(id, reply, shared);
}

fn send_reply(id: Value, reply: Result<Value, RpcError>, shared: &Arc<Mutex<Shared>>) {
    let msg = match reply {
        Ok(v) => response(id, v),
        Err(e) => error_response(id, &e),
    };
    if let Ok(mut g) = shared.lock() {
        let _ = g.send_raw(&msg);
    }
}

fn required_terminal_id(
    map: &Map<String, Value>,
    id: Value,
    shared: &Arc<Mutex<Shared>>,
) -> Option<String> {
    if let Some(tid) = map
        .get("terminalId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(tid.to_owned())
    } else {
        let err = RpcError::new(INVALID_PARAMS, "`terminalId` must be a non-empty string");
        if let Ok(mut g) = shared.lock() {
            let _ = g.send_raw(&error_response(id, &err));
        }
        None
    }
}

fn confine_cwd(raw_cwd: Option<&str>, real_root: &Path) -> Result<PathBuf, RpcError> {
    let Some(raw) = raw_cwd.filter(|s| !s.is_empty()) else {
        return Ok(real_root.to_path_buf());
    };
    let candidate = Path::new(raw);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        if candidate
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "`cwd` must stay inside workspace root",
            ));
        }
        real_root.join(candidate)
    };
    let canon = joined
        .canonicalize()
        .map_err(|e| RpcError::new(INVALID_PARAMS, format!("invalid `cwd` `{raw}`: {e}")))?;
    if !canon.starts_with(real_root) || !canon.is_dir() {
        return Err(RpcError::new(
            INVALID_PARAMS,
            format!("`cwd` `{raw}` escapes the workspace root"),
        ));
    }
    Ok(canon)
}

fn serve_create(
    map: &Map<String, Value>,
    real_root: &Path,
    gov: &ExecGovernor,
) -> Result<Value, RpcError> {
    let command = map
        .get("command")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`command` must be a non-empty string"))?
        .to_owned();
    let args = map.get("args").and_then(Value::as_array).map(|arr| {
        arr.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    let cwd = confine_cwd(map.get("cwd").and_then(Value::as_str), real_root)?;
    let env = map
        .get("env")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let k = item.get("name").and_then(Value::as_str)?;
                    let v = item.get("value").and_then(Value::as_str)?;
                    Some((k.to_owned(), v.to_owned()))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let output_byte_limit = map
        .get("outputByteLimit")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let background = map
        .get("background")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let spec = ExecSpec {
        command,
        args,
        cwd,
        env,
        output_byte_limit,
        wall_timeout: None,
    };
    let created = if background {
        gov.create_background(spec)
    } else {
        gov.create(spec)
    };
    let tid = created.map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({ "terminalId": tid }))
}

fn serve_output(map: &Map<String, Value>, gov: &ExecGovernor) -> Result<Value, RpcError> {
    let tid = map
        .get("terminalId")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`terminalId` required"))?;
    let snap = gov
        .output(tid)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    let mut out = json!({
        "output": snap.output,
        "truncated": snap.truncated,
    });
    if let Some(exit) = &snap.exit_status {
        out["exitStatus"] = exit_to_json(exit);
    }
    Ok(out)
}

fn serve_kill(map: &Map<String, Value>, gov: &ExecGovernor) -> Result<Value, RpcError> {
    let tid = map
        .get("terminalId")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`terminalId` required"))?;
    gov.kill(tid)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({}))
}

fn serve_release(map: &Map<String, Value>, gov: &ExecGovernor) -> Result<Value, RpcError> {
    let tid = map
        .get("terminalId")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, "`terminalId` required"))?;
    gov.release(tid)
        .map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(json!({}))
}

fn exit_to_json(exit: &ExitOutcome) -> Value {
    json!({
        "exitCode": exit.exit_code,
        "signal": exit.signal,
    })
}
