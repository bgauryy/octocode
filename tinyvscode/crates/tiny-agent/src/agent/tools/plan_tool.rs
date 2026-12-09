//! Direct `plan` tool wired to `_tinyeditor/session/plan` without emitting a duplicate tool card.

use std::sync::Mutex;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::{State, ToolScope, ensure_active};
use crate::tools::validate;

pub(in crate::agent) const NAME: &str = "plan";

pub(in crate::agent) fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["entries"],
        "additionalProperties": false,
        "properties": {
            "entries": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["content", "status"],
                    "additionalProperties": false,
                    "properties": {
                        "id": { "type": "string", "minLength": 1 },
                        "content": { "type": "string", "minLength": 1 },
                        "priority": { "type": "string", "enum": ["high", "medium", "low"] },
                        "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                    }
                }
            }
        }
    })
}

pub(in crate::agent) fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": NAME,
            "description": "Replace this session's UI checklist (3+ step work only; shared repo DAG -> `a2a` `tasks`; mark all completed or prune before finishing).",
            "parameters": schema()
        }
    })
}

pub(in crate::agent) fn normalize(
    args: &Value,
    secret: Option<&str>,
) -> Result<(Value, usize, usize)> {
    validate(&schema(), args, "arguments").map_err(anyhow::Error::msg)?;
    let raw_entries = args["entries"]
        .as_array()
        .context("`entries` must be an array")?;
    let mut normalized = Vec::with_capacity(raw_entries.len());
    let mut completed = 0usize;
    for (idx, item) in raw_entries.iter().enumerate() {
        let content = item["content"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .context("Each plan entry requires non-empty `content`")?;
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('\0'))
            .map_or_else(|| format!("step-{}", idx + 1), str::to_owned);
        let priority = item
            .get("priority")
            .and_then(Value::as_str)
            .unwrap_or("medium");
        let status = item["status"]
            .as_str()
            .context("Each plan entry requires `status`")?;
        if let Some(key) = secret.filter(|k| !k.is_empty()) {
            ensure!(
                !content.contains(key) && !id.contains(key),
                "Plan entry contains the provider credential"
            );
        }
        if status == "completed" {
            completed += 1;
        }
        normalized.push(json!({
            "id": id,
            "content": content,
            "priority": priority,
            "status": status
        }));
    }
    let total = normalized.len();
    let payload = json!({ "entries": normalized });
    // Pre-validate against `governance::plan::event` (checks unique IDs) before forwarding.
    crate::direct::plan::event(&payload)?;
    Ok((payload, total, completed))
}

pub(in crate::agent) fn execute(
    scope: &mut ToolScope,
    args: &Value,
    secret: Option<&str>,
    state: &Mutex<State>,
) -> Result<Value> {
    ensure_active(state)?;
    crate::direct::binding::authorize(state)?;
    let (payload, total, completed) = normalize(args, secret)?;
    let reply = (scope.host_request)(crate::direct::plan::METHOD, payload, state)?;
    let body = json!({
        "updated": reply["updated"] == true,
        "total": total,
        "completed": completed,
        "remaining": total.saturating_sub(completed),
    });
    Ok(json!({ "content": [{ "type": "text", "text": body.to_string() }] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn plan_tool_defaults_ids_and_priority_blocks_secrets_and_reports_progress() {
        let mut scope = ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: "/workspace".into(),
            socket: Some(PathBuf::new()),
            external: Vec::new(),
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(|method, params, _| {
                assert_eq!(method, crate::direct::plan::METHOD);
                assert_eq!(params["entries"][0]["id"], "step-1");
                assert_eq!(params["entries"][0]["priority"], "medium");
                assert_eq!(params["entries"][1]["id"], "verify");
                Ok(json!({"updated": true}))
            }),
            update: Box::new(|_| panic!("plan tool must not emit a duplicate tool card")),
        };
        let args = json!({
            "entries": [
                {"content": "Inspect callers", "status": "completed"},
                {"id": "verify", "content": "Run focused tests", "priority": "high", "status": "in_progress"}
            ]
        });
        let res = execute(
            &mut scope,
            &args,
            Some("SECRET"),
            &Mutex::new(State::default()),
        )
        .unwrap();
        let parsed: Value =
            serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            parsed,
            json!({"updated": true, "total": 2, "completed": 1, "remaining": 1})
        );

        let leaked = json!({"entries": [{"content": "Use SECRET", "status": "pending"}]});
        assert!(normalize(&leaked, Some("SECRET")).is_err());
    }
}
