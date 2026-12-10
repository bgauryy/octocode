//! Pure Wasm tool hooks. Preflight fails closed; postflight preserves the tool outcome.
use std::{io::BufReader, sync::Mutex};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use tiny_config::{HookEvent, WasmHook};

use super::{State, ToolCall, ToolScope, connector, ensure_active, safe_tool_output};
use crate::LocalStream;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Allow,
    Deny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    decision: Decision,
    #[serde(default)]
    message: String,
}

pub(super) fn matches(scope: &ToolScope, tool: &str) -> bool {
    scope
        .harness
        .as_ref()
        .is_some_and(|config| config.hooks.iter().any(|h| h.matches(tool)))
}

fn selected(scope: &ToolScope, event: HookEvent, tool: &str) -> Vec<WasmHook> {
    scope.harness.as_ref().map_or_else(Vec::new, |config| {
        config
            .hooks
            .iter()
            .filter(|h| h.event == event && h.matches(tool))
            .cloned()
            .collect()
    })
}

fn evaluate(
    scope: &ToolScope,
    conn: &mut Option<BufReader<LocalStream>>,
    hook: &WasmHook,
    input: &Value,
    state: &Mutex<State>,
) -> Result<Reply> {
    ensure_active(state)?;
    crate::direct::binding::authorize(state)?;
    hook.validate()?;
    ensure!(
        connector::trusted_workspace(scope, conn, state)?,
        "Wasm hooks require a matching trusted workspace"
    );
    let mut arguments = json!({"wasmPath": hook.wasm_path, "inputJson": input.to_string()});
    if let Some(plugin) = &hook.plugin {
        arguments["pluginId"] = json!(plugin);
    }
    let response = connector::connector_call(
        scope,
        conn,
        &ToolCall {
            id: "wasm-hook",
            name: "wasm_eval",
            args: arguments,
        },
        state,
    )?;
    ensure!(
        response["isError"] != true,
        "Wasm hook evaluator failed: {response}"
    );
    let text = response["content"][0]["text"]
        .as_str()
        .context("Wasm hook evaluator returned no text")?;
    let output: Value =
        serde_json::from_str(text).context("Invalid Wasm hook evaluator response")?;
    serde_json::from_value(output["output"].clone())
        .context("Hook must return {decision: allow|deny, message?: string}")
}

fn input(call: &ToolCall<'_>, event: HookEvent, secret: Option<&str>) -> Value {
    let mut value = json!({"version": 1, "event": event, "tool": {"id": call.id, "name": call.name, "arguments": call.args}});
    if let Some(secret) = secret {
        super::scrub(&mut value, secret);
    }
    value
}

pub(super) fn before(
    scope: &ToolScope,
    conn: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    secret: Option<&str>,
    state: &Mutex<State>,
) -> Result<()> {
    for hook in selected(scope, HookEvent::BeforeTool, call.name) {
        let reply = evaluate(
            scope,
            conn,
            &hook,
            &input(call, HookEvent::BeforeTool, secret),
            state,
        )
        .with_context(|| {
            format!(
                "Before-tool Wasm hook `{}` failed; tool not run",
                hook.wasm_path
            )
        })?;
        if matches!(reply.decision, Decision::Deny) {
            bail!(
                "Before-tool Wasm hook `{}` denied `{}`; tool not run: {}",
                hook.wasm_path,
                call.name,
                reply.message
            );
        }
    }
    ensure_active(state)
}

/// Hook reports are additive. A failed postflight never replaces an already executed result.
pub(super) fn after(
    scope: &ToolScope,
    conn: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    outcome: Result<Value>,
    secret: Option<&str>,
    state: &Mutex<State>,
) -> Result<Value> {
    let hooks = selected(scope, HookEvent::AfterTool, call.name);
    if hooks.is_empty() {
        return outcome;
    }
    let mut payload = input(call, HookEvent::AfterTool, secret);
    payload["outcome"] = match &outcome {
        Ok(value) => json!({"result": value}),
        Err(error) => json!({"error": format!("{error:#}")}),
    };
    if let Some(secret) = secret {
        super::scrub(&mut payload, secret);
    }
    let reports: Vec<Value> = hooks.iter().map(|hook| {
        match evaluate(scope, conn, hook, &payload, state) {
            Ok(reply) => json!({"hook": hook.wasm_path, "decision": match reply.decision { Decision::Allow => "allow", Decision::Deny => "deny" }, "message": reply.message}),
            Err(error) => json!({"hook": hook.wasm_path, "error": format!("{error:#}")}),
        }
    }).collect();
    let report = json!({"event": "after-tool", "toolOutcomeUnchanged": true, "reports": reports});
    match outcome {
        Ok(mut value) => {
            let note = json!({"type": "text", "text": format!("Wasm after-tool checks (the tool attempt has finished; these cannot undo it): {report}")});
            if let Some(content) = value.get_mut("content").and_then(Value::as_array_mut) {
                content.push(note);
            } else if let Some(object) = value.as_object_mut() {
                object.insert("wasmHookReport".into(), report);
            } else {
                value = json!({"result": value, "hookReport": report});
            }
            Ok(safe_tool_output(value, secret))
        }
        Err(error) => Err(anyhow::anyhow!(super::redact(
            &format!("{error:#}\nAfter-tool checks (original tool failed): {report}"),
            secret
        ))),
    }
}

#[cfg(test)]
mod tests;
