//! Only compact, public tool metadata belongs in conversation cards. Consent uses the full proposal.
use super::{ToolCall, Value, json};

pub(super) fn tool(call: &ToolCall<'_>, status: &str) -> Value {
    let (kind, title) = match call.name {
        "read" => ("read", "Read file"),
        "edit" => ("edit", "Edit file"),
        "write" => ("edit", "Write file"),
        "search" => ("search", "Search workspace"),
        "bash" => ("execute", "Run shell command"),
        "wasm_eval" => ("execute", "Run WebAssembly"),
        "context" => ("read", "Inspect workspace"),
        "compact" => ("other", "Compact conversation"),
        "delegate" => ("other", "Advisory agent"),
        name => ("other", name),
    };
    let mut event = json!({"sessionUpdate":if status=="pending" {"tool_call"}else{"tool_call_update"}, "toolCallId": call.id,"title":title,"kind":kind,"status":status});
    if call.name == "delegate"
        && let Some(model) = call.args["model"].as_str()
    {
        event["title"] = json!(format!("Advisory agent · {model}"));
    }
    if matches!(
        call.name,
        "read" | "edit" | "write" | "open" | "diagnostics" | "lsp"
    ) && let Some(path) = call.args["path"].as_str()
    {
        event["locations"] = json!([{"path":path}]);
    }
    event
}

pub(super) fn finished(
    call: &ToolCall<'_>,
    result: &super::Result<Value>,
    visible: bool,
    key: Option<&str>,
) -> Value {
    let success = result.as_ref().is_ok_and(|value| value["isError"] != true);
    let mut update = tool(call, if success { "completed" } else { "failed" });
    match result {
        Err(err) => update["error"] = json!(super::redact(&err.to_string(), key)),
        Ok(value) if visible && success && call.name == "delegate" => {
            if let Some(reply) = value["content"][0]["text"]
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                && let (Some(model), Some(answer), Some(task)) = (
                    reply["model"].as_str(),
                    reply["result"].as_str(),
                    call.args["task"].as_str(),
                )
            {
                update["title"] = json!(format!("Advisory agent · {model}"));
                update["content"] = json!([{"type":"content","content":{"type":"text","text":format!("{task}\n\n{answer}")}}]);
            }
        }
        Ok(value) if visible => {
            let blocks: Vec<_> = value["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .map(|text| json!({"type":"content","content":{"type":"text","text":text}}))
                .collect();
            if !blocks.is_empty() {
                update["content"] = Value::Array(blocks);
            }
        }
        _ => {}
    }
    update
}

pub(super) fn omit_skill_bodies(external: &super::Catalog, results: &mut [(Value, Value)]) -> bool {
    // Remote skill instructions are verified and approved for this turn. A resumed chat
    // keeps the origin and revision receipt, and must approve a fresh read for the bytes.
    let mut omitted = false;
    for (raw, result) in results {
        if raw["function"]["name"]
            .as_str()
            .is_some_and(|name| external.is_skill(name))
            && let Some(object) = result.as_object_mut()
        {
            omitted |= object.remove("untrustedContent").is_some();
        }
    }
    omitted
}

pub(super) fn contains_secret(value: &Value, secret: Option<&str>) -> bool {
    match value {
        Value::String(text) => secret.is_some_and(|key| text.contains(key)),
        Value::Array(items) => items.iter().any(|item| contains_secret(item, secret)),
        Value::Object(fields) => fields.iter().any(|(key, item)| {
            secret.is_some_and(|secret| key.contains(secret)) || contains_secret(item, secret)
        }),
        _ => false,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advisory_card_identifies_the_model_and_shows_the_question_and_reply() {
        let call = ToolCall {
            id: "c",
            name: "delegate",
            args: json!({"model":"reviewer","task":"Check the return type","context":"approved excerpt"}),
        };
        let result = Ok(
            json!({"content":[{"type":"text","text":json!({"model":"reviewer","result":"It returns a slice."}).to_string()}]}),
        );
        let event = finished(&call, &result, true, None);
        assert_eq!(event["title"], "Advisory agent · reviewer");
        let output = event["content"][0]["content"]["text"].as_str().unwrap();
        assert_eq!(output, "Check the return type\n\nIt returns a slice.");
        assert!(!event.to_string().contains("approved excerpt"));
    }
}
