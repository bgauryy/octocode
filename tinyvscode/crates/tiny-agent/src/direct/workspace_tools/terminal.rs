//! Consent-bound ACP terminal execution.
use super::{Context, Mutex, Result, State, ToolScope, Value, ensure, ensure_active, json};

pub(super) fn bash_command(args: &Value) -> Result<&str> {
    ensure!(
        args.as_object().is_some_and(|m| m.len() == 1),
        "Bash expects one command"
    );
    args["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        .context("Bash expects a valid command")
}

pub(super) fn bash(scope: &mut ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let command = bash_command(args)?;
    let terminal = (scope.host_request)(
        "terminal/create",
        json!({
            "command":"/bin/bash","args":["-c", command],"cwd":scope.cwd,"outputByteLimit":65536
        }),
        state,
    )?;
    let id = terminal["terminalId"]
        .as_str()
        .context("The editor did not create a terminal")?;
    let session = json!({"terminalId":id});
    let result = (|| {
        ensure_active(state)?;
        (scope.host_request)("terminal/wait_for_exit", session.clone(), state)?;
        (scope.host_request)("terminal/output", session.clone(), state)
    })();
    let release = (scope.host_request)("terminal/release", session, state);
    let output = result?;
    release?;
    Ok(output)
}
