//! Sandboxed data and code transformations (`wasm`, `python`, `node`).
//! Applying any proposed change to the workspace remains a separate revision-checked `edit`.
use super::{LocalStream, State, ToolCall, ToolScope, connector};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io::BufReader, sync::Mutex};

mod sandbox;

pub(super) fn definition() -> Value {
    json!({"type":"function","function":{
        "name":"codemod",
        "description":"Isolated transform (no network/FS; apply output via `edit`): `wasm` takes `wasmPath` XOR `wasmBase64`; `python`/`node` runs `source` (JSON stdin `inputJson` default `{}` -> JSON stdout).",
        "parameters":{"type":"object","additionalProperties":false,"required":["runtime"],
            "properties":{
                "runtime":{"type":"string","enum":["wasm","python","node"]},
                "source":{"type":"string","minLength":1},
                "inputJson":{},
                "wasmBase64":{"type":"string","minLength":1},
                "wasmPath":{"type":"string","minLength":1}
            }
        }
    }})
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
