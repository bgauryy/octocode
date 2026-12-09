use super::*;
use crate::direct::{
    Wire,
    workspace_tools::{ToolCall, display},
};

fn terminal_host(status: Value, snapshot: Value, acknowledge_release: bool) -> ToolScope {
    ToolScope {
        cwd: "/workspace".into(),
        socket: None,
        can_bash: true,
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        harness: None,
        permissions: std::sync::Arc::default(),
        host_request: Box::new(move |method, _, _| {
            Ok(match method {
                "terminal/create" => json!({"terminalId":"verify"}),
                "terminal/wait_for_exit" => status.clone(),
                "terminal/output" => {
                    json!({"output":"proof","truncated":false,"exitStatus":snapshot})
                }
                "terminal/kill" => json!({}),
                "terminal/release" if acknowledge_release => json!({}),
                "terminal/release" => anyhow::bail!("Editor disconnected"),
                _ => panic!("Unexpected host request {method}"),
            })
        }),
        update: Box::new(|_| Ok(())),
    }
}

#[test]
fn failed_release_preserves_the_verified_command_outcome() {
    let mut scope = terminal_host(json!({"exitCode":0}), Value::Null, false);
    let output = bash(
        &mut scope,
        &json!({"command":"verify"}),
        &Mutex::new(State::default()),
    )
    .unwrap();
    assert_eq!(output["exitStatus"]["exitCode"], 0);
    assert!(output["cleanupWarning"].is_string());
}

#[test]
fn async_background_bash_starts_polls_releases_and_cleans_up_orphans() {
    let state = Mutex::new(State::default());
    let mut running_scope = terminal_host(Value::Null, Value::Null, true);
    let started = bash(
        &mut running_scope,
        &json!({"action":"start","command":"cargo test"}),
        &state,
    )
    .unwrap();
    assert_eq!(started["terminalId"], "verify");
    assert_eq!(started["status"], "running");

    let still_running = bash(
        &mut running_scope,
        &json!({"action":"poll","terminalId":"verify"}),
        &state,
    )
    .unwrap();
    assert_eq!(still_running["status"], "running");
    assert!(state.lock().unwrap().bg_terminals.contains("verify"));

    let mut done_scope = terminal_host(Value::Null, json!({"exitCode":0}), true);
    let done = bash(
        &mut done_scope,
        &json!({"action":"poll","terminalId":"verify"}),
        &state,
    )
    .unwrap();
    assert_eq!(done["status"], "completed");
    assert!(!state.lock().unwrap().bg_terminals.contains("verify"));

    // Start another and confirm turn cleanup kills + releases it.
    let _ = bash(
        &mut running_scope,
        &json!({"action":"start","command":"sleep 30"}),
        &state,
    )
    .unwrap();
    cleanup_bg_terminals(&mut running_scope, &state);
    assert!(state.lock().unwrap().bg_terminals.is_empty());
}

#[test]
fn command_outcome_agrees_across_acp_chat_and_provider_feedback() {
    let call = ToolCall {
        id: "verify",
        name: "bash",
        args: json!({"command":"verify"}),
    };
    let raw = json!({"id":call.id,"function":{"name":call.name}});
    for (status, snapshot, failed, receipt) in [
        (json!({"exitCode":0}), Value::Null, false, "Exit code 0"),
        (json!({"exitCode":3}), Value::Null, true, "Exit code 3"),
        (json!({"signal":"SIGTERM"}), Value::Null, true, "SIGTERM"),
        (Value::Null, json!({"exitCode":2}), true, "Exit code 2"),
        (Value::Null, Value::Null, true, "exit status unavailable"),
    ] {
        let mut scope = terminal_host(status, snapshot, true);
        let result = bash(&mut scope, &call.args, &Mutex::new(State::default()));
        let event = display::finished(&call, &result, true, None);
        assert_eq!(event["status"], if failed { "failed" } else { "completed" });
        assert!(
            event["content"][0]["content"]["text"]
                .as_str()
                .unwrap()
                .contains(receipt)
        );
        let result = result.unwrap();
        assert_eq!(result["isError"] == true, failed);
        let rows = Wire::AnthropicMessages {
            adaptive_thinking: false,
        }
        .results(&Value::Null, &[(raw.clone(), result)]);
        assert_eq!(rows[0]["content"][0]["is_error"], failed);
    }
}

#[test]
fn failed_background_cleanup_retains_ownership_and_reports_failure() {
    let state = Mutex::new(State::default());
    state.lock().unwrap().bg_terminals.insert("verify".into());
    let mut scope = terminal_host(Value::Null, Value::Null, false);
    scope.host_request = Box::new(|_, _, _| anyhow::bail!("Editor disconnected"));
    let result = bash(
        &mut scope,
        &json!({"action":"kill","terminalId":"verify"}),
        &state,
    );
    assert!(
        result.is_err(),
        "unacknowledged kill must not report success"
    );
    assert!(state.lock().unwrap().bg_terminals.contains("verify"));
}

#[test]
fn completed_background_job_reports_release_failure_and_retains_cleanup() {
    let state = Mutex::new(State::default());
    state.lock().unwrap().bg_terminals.insert("verify".into());
    let mut scope = terminal_host(Value::Null, json!({"exitCode":0}), false);
    let result = bash(
        &mut scope,
        &json!({"action":"poll","terminalId":"verify"}),
        &state,
    )
    .unwrap();
    assert_eq!(result["status"], "completed");
    assert!(result["cleanupWarning"].is_string());
    assert!(state.lock().unwrap().bg_terminals.contains("verify"));
}
