//! Consent-bound ACP terminal execution: synchronous `run` and async background `start` / `poll` / `kill`.
use std::time::{Duration, Instant};

use super::{Context, Mutex, Result, State, ToolScope, Value, bail, ensure, ensure_active, json};

#[cfg(unix)]
pub(in crate::agent) fn resolve_posix_shell() -> Option<&'static str> {
    [
        "/bin/bash",
        "/usr/bin/bash",
        "/usr/local/bin/bash",
        "/bin/sh",
    ]
    .into_iter()
    .find(|candidate| std::path::Path::new(candidate).is_file())
}

pub(in crate::agent) fn resolve_shell_runner() -> Option<(&'static str, &'static str)> {
    #[cfg(unix)]
    {
        resolve_posix_shell().map(|sh| (sh, "-c"))
    }
    #[cfg(windows)]
    {
        for (candidate, flag) in [
            (r"C:\Program Files\Git\bin\bash.exe", "-c"),
            (r"C:\Program Files (x86)\Git\bin\bash.exe", "-c"),
            (
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                "-Command",
            ),
            (r"C:\Windows\System32\cmd.exe", "/C"),
        ] {
            if std::path::Path::new(candidate).is_file() {
                return Some((candidate, flag));
            }
        }
        Some(("cmd.exe", "/C"))
    }
}

pub(in crate::agent) fn schema() -> Value {
    json!({
        "type": "object",
        "required": [],
        "additionalProperties": false,
        "properties": {
            "action": { "type": "string", "enum": ["run", "start", "poll", "kill"] },
            "command": { "type": "string", "minLength": 1 },
            "terminalId": { "type": "string", "minLength": 1 },
            "waitMs": { "type": "integer", "minimum": 0, "maximum": 30000 }
        }
    })
}

pub(super) fn effective_action(args: &Value) -> &str {
    args.get("action").and_then(Value::as_str).unwrap_or("run")
}

pub(super) fn validate_bash_args(args: &Value, state: &Mutex<State>) -> Result<Option<String>> {
    crate::tools::validate(&schema(), args, "arguments").map_err(anyhow::Error::msg)?;
    match effective_action(args) {
        "run" | "start" => {
            ensure!(
                args.get("terminalId").is_none() && args.get("waitMs").is_none(),
                "`bash` run/start accepts `command` only"
            );
            let cmd = args["command"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
                .context("Bash expects a non-empty `command`")?;
            Ok(Some(cmd.to_owned()))
        }
        "poll" | "kill" => {
            ensure!(
                args.get("command").is_none(),
                "`bash` poll/kill accepts `terminalId` (not `command`)"
            );
            if effective_action(args) == "kill" {
                ensure!(
                    args.get("waitMs").is_none(),
                    "`bash` kill does not accept `waitMs`"
                );
            }
            let tid = args["terminalId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .context("`bash` poll/kill requires `terminalId`")?;
            let owned = state
                .lock()
                .expect("turn state mutex")
                .bg_terminals
                .contains(tid);
            ensure!(
                owned,
                "Unknown or already closed background `terminalId` `{tid}`. Start a job via `bash` (`action: \"start\"`) or pass an active `terminalId`"
            );
            Ok(None)
        }
        other => bail!("Unsupported bash action `{other}`"),
    }
}

pub(super) fn bash(scope: &mut ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let cmd_opt = validate_bash_args(args, state)?;
    match effective_action(args) {
        "run" => run_sync(scope, cmd_opt.as_deref().expect("validated command"), state),
        "start" => start_bg(scope, cmd_opt.as_deref().expect("validated command"), state),
        "poll" => poll_bg(scope, args, state),
        "kill" => kill_bg(scope, args, state),
        other => bail!("Unsupported bash action `{other}`"),
    }
}

fn run_sync(scope: &mut ToolScope, command: &str, state: &Mutex<State>) -> Result<Value> {
    let (shell, flag) = resolve_shell_runner().context("No shell executable found")?;
    let terminal = (scope.host_request)(
        "terminal/create",
        json!({
            "command": shell, "args": [flag, command], "cwd": scope.cwd, "outputByteLimit": 65536
        }),
        state,
    )?;
    let id = terminal["terminalId"]
        .as_str()
        .context("The editor did not create a terminal")?;
    let session = json!({"terminalId": id});
    let result = (|| {
        ensure_active(state)?;
        let exit = (scope.host_request)("terminal/wait_for_exit", session.clone(), state)?;
        let mut output = (scope.host_request)("terminal/output", session.clone(), state)?;
        ensure!(output["output"].is_string(), "Terminal output unavailable");
        if exit["exitCode"].is_i64() || exit["signal"].is_string() {
            output["exitStatus"] = exit;
        }
        if output["exitStatus"]["exitCode"].as_i64() != Some(0)
            || output["exitStatus"]["signal"].is_string()
        {
            output["isError"] = json!(true);
        }
        Ok::<_, anyhow::Error>(output)
    })();
    let release = (scope.host_request)("terminal/release", session, state);
    let mut output = result?;
    if release.is_err() {
        output["cleanupWarning"] = json!("The editor did not acknowledge terminal release.");
    }
    Ok(output)
}

fn start_bg(scope: &mut ToolScope, command: &str, state: &Mutex<State>) -> Result<Value> {
    let (shell, flag) = resolve_shell_runner().context("No shell executable found")?;
    let terminal = (scope.host_request)(
        "terminal/create",
        json!({
            "command": shell,
            "args": [flag, command],
            "cwd": scope.cwd,
            "outputByteLimit": 65536,
            "background": true
        }),
        state,
    )?;
    let id = terminal["terminalId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("The editor did not create a terminal")?;
    state
        .lock()
        .expect("turn state mutex")
        .bg_terminals
        .insert(id.to_owned());
    Ok(json!({ "terminalId": id, "status": "running", "output": "" }))
}

fn poll_bg(scope: &mut ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let tid = args["terminalId"].as_str().expect("validated terminalId");
    let wait_ms = args.get("waitMs").and_then(Value::as_u64).unwrap_or(0);
    let deadline = Instant::now() + Duration::from_millis(wait_ms.min(30_000));
    let session = json!({"terminalId": tid});
    loop {
        ensure_active(state)?;
        let mut snap = (scope.host_request)("terminal/output", session.clone(), state)?;
        ensure!(snap["output"].is_string(), "Terminal output unavailable");
        let finished =
            snap["exitStatus"]["exitCode"].is_i64() || snap["exitStatus"]["signal"].is_string();
        if finished {
            if (scope.host_request)("terminal/release", session, state).is_ok() {
                state
                    .lock()
                    .expect("turn state mutex")
                    .bg_terminals
                    .remove(tid);
            } else {
                snap["cleanupWarning"] = json!("The editor did not acknowledge terminal release.");
            }
            let ok = snap["exitStatus"]["exitCode"].as_i64() == Some(0)
                && !snap["exitStatus"]["signal"].is_string();
            snap["terminalId"] = json!(tid);
            snap["status"] = json!(if ok { "completed" } else { "failed" });
            if !ok {
                snap["isError"] = json!(true);
            }
            return Ok(snap);
        }
        if Instant::now() >= deadline {
            snap["terminalId"] = json!(tid);
            snap["status"] = json!("running");
            return Ok(snap);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kill_bg(scope: &mut ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let tid = args["terminalId"].as_str().expect("validated terminalId");
    let session = json!({"terminalId": tid});
    let killed = (scope.host_request)("terminal/kill", session.clone(), state);
    let released = (scope.host_request)("terminal/release", session, state);
    // Release also terminates the process, so either acknowledgement proves it stopped.
    if released.is_ok() {
        state
            .lock()
            .expect("turn state mutex")
            .bg_terminals
            .remove(tid);
    } else {
        killed.context("The editor did not acknowledge terminal kill or release")?;
    }
    let mut output = json!({ "terminalId": tid, "status": "killed", "output": "" });
    if released.is_err() {
        output["cleanupWarning"] = json!("The editor did not acknowledge terminal release.");
    }
    Ok(output)
}

/// Kills and releases any background terminals left open when a turn ends or cancels.
pub(in crate::agent) fn cleanup_bg_terminals(scope: &mut ToolScope, state: &Mutex<State>) {
    let remaining: Vec<String> =
        std::mem::take(&mut state.lock().expect("turn state mutex").bg_terminals)
            .into_iter()
            .collect();
    for tid in remaining {
        let session = json!({"terminalId": tid});
        let _ = (scope.host_request)("terminal/kill", session.clone(), state);
        let _ = (scope.host_request)("terminal/release", session, state);
    }
}

#[cfg(test)]
mod tests;
