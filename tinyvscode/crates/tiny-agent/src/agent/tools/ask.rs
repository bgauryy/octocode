//! Native structured `ask` tool over ACP `session/request_permission`, requiring no double consent.

use std::sync::Mutex;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{State, ToolScope, ensure_active};
use crate::tools::validate;
use crate::window::{AskOutcome, AskPrompt, CANCELLED, CUSTOM_OPTION_ID};

pub(in crate::agent) const NAME: &str = "ask";

pub(in crate::agent) fn definition() -> Value {
    let spec = crate::tools::find(NAME).expect("built-in ask tool spec");
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": (spec.schema)()
        }
    })
}

pub(in crate::agent) fn parse(args: &Value, secret: Option<&str>) -> Result<AskPrompt> {
    let spec = crate::tools::find(NAME).expect("built-in ask tool spec");
    validate(&(spec.schema)(), args, "arguments").map_err(anyhow::Error::msg)?;
    let map = args
        .as_object()
        .context("`ask` arguments must be an object")?;
    let prompt = crate::tools::parse_ask_prompt(map)?;
    if let Some(key) = secret.filter(|k| !k.is_empty()) {
        ensure!(
            !prompt.question.contains(key)
                && prompt.title.as_deref().is_none_or(|t| !t.contains(key))
                && prompt.options.iter().all(|o| {
                    !o.id.contains(key)
                        && !o.label.contains(key)
                        && o.description.as_deref().is_none_or(|d| !d.contains(key))
                }),
            "The question contains the provider credential"
        );
    }
    Ok(prompt)
}

pub(in crate::agent) fn format_card_title(prompt: &AskPrompt) -> String {
    let heading = prompt.title.as_deref().unwrap_or("Question");
    let mut lines = vec![format!("{heading}\n{}", prompt.question)];
    let details: Vec<String> = prompt
        .options
        .iter()
        .filter_map(|opt| {
            let desc = opt.description.as_deref()?;
            Some(format!("• {}: {desc}", opt.label))
        })
        .collect();
    if !details.is_empty() {
        lines.push(details.join("\n"));
    }
    lines.join("\n\n")
}

pub(in crate::agent) fn execute(
    scope: &mut ToolScope,
    call_id: &str,
    args: &Value,
    secret: Option<&str>,
    state: &Mutex<State>,
) -> Result<Value> {
    ensure_active(state)?;
    super::binding::authorize(state)?;
    let prompt = parse(args, secret)?;
    let title = format_card_title(&prompt);
    let options: Vec<Value> = prompt
        .options
        .iter()
        .map(|opt| {
            json!({
                "optionId": opt.id,
                "name": opt.label,
                "kind": "allow_once",
            })
        })
        .collect();
    let response = (scope.host_request)(
        "session/request_permission",
        json!({
            "toolCall": {
                "toolCallId": call_id,
                "title": title,
                "status": "pending"
            },
            "options": options,
            "_meta": { "tinyeditor/promptKind": "ask" }
        }),
        state,
    )?;
    ensure_active(state)?;
    let outcome = decode_outcome(&prompt, &response, secret)?;
    let body = match outcome {
        AskOutcome::Answered { id, label } => {
            json!({ "status": "answered", "selectedId": id, "selectedLabel": label })
        }
        AskOutcome::Custom { text } => {
            json!({ "status": "answered", "selectedId": "custom", "selectedLabel": text, "customText": text })
        }
        AskOutcome::Cancelled => json!({
            "status": CANCELLED,
            "selectedId": Value::Null,
            "note": "The user dismissed the question without selecting an option."
        }),
    };
    Ok(json!({
        "content": [{ "type": "text", "text": body.to_string() }]
    }))
}

fn decode_outcome(
    prompt: &AskPrompt,
    response: &Value,
    secret: Option<&str>,
) -> Result<AskOutcome> {
    let outcome = &response["outcome"];
    match outcome["outcome"].as_str() {
        Some("cancelled") | None if response["outcome"].is_null() => Ok(AskOutcome::Cancelled),
        Some("cancelled") => Ok(AskOutcome::Cancelled),
        Some("selected") => {
            let chosen = outcome["optionId"]
                .as_str()
                .context("Missing selected optionId in `ask` response")?;
            if chosen == CUSTOM_OPTION_ID {
                let raw = outcome["customText"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.contains('\0'))
                    .context("Missing non-empty customText in `ask` response")?;
                let safe =
                    secret.map_or_else(|| raw.to_owned(), |key| raw.replace(key, "[redacted]"));
                return Ok(AskOutcome::Custom { text: safe });
            }
            let Some(opt) = prompt.options.iter().find(|o| o.id == chosen) else {
                bail!("Host returned unrecognized `ask` option `{chosen}`");
            };
            Ok(AskOutcome::Answered {
                id: opt.id.clone(),
                label: opt.label.clone(),
            })
        }
        Some(other) => bail!("Unsupported `ask` outcome `{other}`"),
        None => bail!("Malformed `ask` response from host"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn test_scope(
        mut reply: impl FnMut(&str, Value) -> Result<Value> + Send + 'static,
    ) -> ToolScope {
        ToolScope {
            client_name: "Tiny Agent".into(),
            selected_skill: None,
            harness: None,
            cwd: "/workspace".into(),
            socket: Some(PathBuf::new()),
            external: Vec::new(),
            hot_mcp: std::collections::BTreeMap::new(),
            can_bash: false,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(move |method, params, _| reply(method, params)),
            update: Box::new(|_| Ok(())),
        }
    }

    #[test]
    fn ask_presents_structured_choices_rejects_forged_answers_and_handles_cancel() {
        let args = json!({
            "title": "Database target",
            "question": "Which migration strategy should we apply?",
            "options": [
                {"id": "expand", "label": "Expand & contract (Recommended)", "description": "Zero downtime"},
                {"id": "inplace", "label": "In-place alter", "description": "Locks table briefly"}
            ]
        });
        let mut scope = test_scope(|method, params| {
            assert_eq!(method, "session/request_permission");
            assert_eq!(params["_meta"]["tinyeditor/promptKind"], "ask");
            let title = params["toolCall"]["title"].as_str().unwrap();
            assert!(title.contains("Database target") && title.contains("Zero downtime"));
            assert_eq!(params["options"].as_array().unwrap().len(), 2);
            Ok(json!({"outcome": {"outcome": "selected", "optionId": "expand"}}))
        });
        let res = execute(
            &mut scope,
            "ask-1",
            &args,
            Some("SECRET"),
            &Mutex::new(State::default()),
        )
        .unwrap();
        let parsed: Value =
            serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["status"], "answered");
        assert_eq!(parsed["selectedId"], "expand");
        assert_eq!(parsed["selectedLabel"], "Expand & contract (Recommended)");

        let mut cancelled_scope =
            test_scope(|_, _| Ok(json!({"outcome": {"outcome": "cancelled"}})));
        let cancelled = execute(
            &mut cancelled_scope,
            "ask-2",
            &args,
            None,
            &Mutex::new(State::default()),
        )
        .unwrap();
        let parsed_cancel: Value =
            serde_json::from_str(cancelled["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed_cancel["status"], "cancelled");

        let mut forged_scope = test_scope(|_, _| {
            Ok(json!({"outcome": {"outcome": "selected", "optionId": "injected"}}))
        });
        assert!(
            execute(
                &mut forged_scope,
                "ask-3",
                &args,
                None,
                &Mutex::new(State::default())
            )
            .is_err()
        );

        let mut leaked = args.clone();
        leaked["question"] = json!("Should we use SECRET?");
        assert!(parse(&leaked, Some("SECRET")).is_err());
    }

    #[test]
    fn ask_accepts_custom_user_text_and_redacts_secrets() {
        let args = json!({
            "question": "Which strategy?",
            "options": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]
        });
        let mut custom_scope = test_scope(|_, _| {
            Ok(json!({
                "outcome": {
                    "outcome": "selected",
                    "optionId": "__custom__",
                    "customText": "Custom strategy with SECRET"
                }
            }))
        });
        let custom = execute(
            &mut custom_scope,
            "ask-custom",
            &args,
            Some("SECRET"),
            &Mutex::new(State::default()),
        )
        .unwrap();
        let parsed: Value =
            serde_json::from_str(custom["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["status"], "answered");
        assert_eq!(parsed["selectedId"], "custom");
        assert_eq!(parsed["customText"], "Custom strategy with [redacted]");
    }
}
