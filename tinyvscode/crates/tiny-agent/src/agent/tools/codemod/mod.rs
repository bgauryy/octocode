//! Sandboxed data and code transformations (`wasm`, `python`, `node`).
//! Applying any proposed change to the workspace remains a separate revision-checked `edit`.
use super::{LocalStream, State, ToolCall, ToolScope, connector};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io::BufReader, sync::Mutex};

mod registry;
mod sandbox;

pub(super) fn definition() -> Value {
    json!({"type":"function","function":{
        "name":"codemod",
        "description":"Named bundles: action=list/inspect/save/run; run requires id+digest. Save manifest with name, description, version, runtime, source, inputSchema/outputSchema and fixtures. One-off isolated transform (no network/workspace writes; native script read access varies by OS; apply output via `edit`): `wasm` takes `wasmPath` XOR `wasmBase64`; `python`/`node` runs `source` (JSON stdin `inputJson` default `{}` -> JSON stdout).",
        "parameters":{"type":"object","additionalProperties":false,"required":[],
            "properties":{
                "action":{"type":"string","enum":["list","inspect","save","run"]},
                "id":{"type":"string"},"digest":{"type":"string"},"manifest":registry::manifest_schema(),
                "query":{"type":"string"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1},
                "runtime":{"type":"string","enum":["wasm","python","node"]},
                "source":{"type":"string","minLength":1},
                "inputJson":{},
                "wasmBase64":{"type":"string","minLength":1},
                "wasmPath":{"type":"string","minLength":1}
            }
        }
    }})
}

pub(super) fn policy(
    scope: &ToolScope,
    args: &Value,
) -> Result<(String, crate::direct::permissions::PermissionScope)> {
    use crate::direct::permissions::PermissionScope;
    if matches!(args["action"].as_str(), Some("list" | "inspect")) {
        return Ok(("Inspect named codemods".into(), PermissionScope::SafeRead));
    }
    let runtime = registry::runtime(scope, args)?;
    Ok((
        format!("{runtime} in {}\nArguments: {args}", scope.cwd),
        PermissionScope::Codemod {
            cwd: scope.cwd.clone(),
            runtime,
        },
    ))
}

fn normalized_wasm_input(raw: Option<&Value>) -> String {
    match raw {
        None | Some(Value::Null) => "{}".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn normalized_script_input(raw: Option<&Value>) -> Value {
    match raw {
        None => json!({}),
        Some(Value::String(s)) => {
            serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.clone()))
        }
        Some(other) => other.clone(),
    }
}

pub(super) fn execute(
    scope: &ToolScope,
    connection: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    let args = &call.args;
    crate::tools::validate(&definition()["function"]["parameters"], args, "codemod")
        .map_err(anyhow::Error::msg)?;
    ensure!(
        connector::trusted_workspace(scope, connection, state)?,
        "Codemod requires a matching trusted workspace"
    );
    if args.get("action").is_some() {
        return registry::execute(scope, args, state);
    }
    if args["runtime"] == "wasm" {
        ensure!(
            args.get("source").is_none(),
            "Select a wasmPath or wasmBase64 module"
        );
        ensure!(
            args.get("wasmPath").is_some() != args.get("wasmBase64").is_some(),
            "Supply exactly one WASM module"
        );
        let mut wasm = json!({"inputJson": normalized_wasm_input(args.get("inputJson"))});
        for key in ["wasmPath", "wasmBase64"] {
            if let Some(value) = args.get(key) {
                wasm[key] = value.clone();
            }
        }
        return connector::connector_call(
            scope,
            connection,
            &ToolCall {
                id: call.id,
                name: "wasm_eval",
                args: wasm,
            },
            state,
        );
    }
    ensure!(
        args.get("wasmPath").is_none() && args.get("wasmBase64").is_none(),
        "Script runtimes accept source text"
    );
    let source = args["source"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("Missing codemod source")?;
    let runtime = args["runtime"].as_str().context("Missing runtime")?;
    let input = normalized_script_input(args.get("inputJson"));
    let output = sandbox::run(runtime, source, &input, state)?;
    Ok(json!({"content":[{"type":"text","text":json!({"output":output}).to_string()}]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_discovery_needs_no_runtime_and_save_uses_manifest_runtime() {
        let scope = ToolScope {
            client_name: "fixture".into(),
            selected_skill: None,
            harness: None,
            cwd: "/fixture".into(),
            socket: None,
            external: vec![],
            hot_mcp: std::collections::BTreeMap::default(),
            can_bash: false,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(|_, _, _| anyhow::bail!("no effects")),
            update: Box::new(|_| Ok(())),
        };
        for action in ["list", "inspect"] {
            assert!(matches!(
                policy(&scope, &json!({"action":action})).unwrap().1,
                crate::direct::permissions::PermissionScope::SafeRead
            ));
        }
        let manifest = json!({"id":"home/example-v1","name":"Example","description":"Return a string","version":"1","runtime":"python","source":"import json; print(json.dumps('ok'))","inputSchema":{},"outputSchema":{"type":"string"},"fixtures":[{"input":null,"output":"ok"}]});
        let args = json!({"action":"save","manifest":manifest});
        assert!(
            crate::tools::validate(&definition()["function"]["parameters"], &args, "args").is_ok()
        );
        assert!(
            matches!(policy(&scope, &args).unwrap().1, crate::direct::permissions::PermissionScope::Codemod { runtime, .. } if runtime == "python")
        );
        let mut invalid = args;
        invalid["manifest"]["fixtures"][0] = json!({"inputJson":null,"output":"ok"});
        assert!(
            crate::tools::validate(&definition()["function"]["parameters"], &invalid, "args")
                .is_err()
        );
    }
}
