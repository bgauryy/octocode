//! Project only vendor items intended for display. Opaque reasoning, tool arguments and raw traces stay local.
use super::{To, Value, json};

pub(in crate::codex) fn notify(thread: &str, update: &Value) -> (To, Value) {
    (
        To::Editor,
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":thread,"update":update}}),
    )
}

pub(super) fn live(method: &str, p: &Value, secret: &str) -> Option<Value> {
    let kind = match method {
        "item/agentMessage/delta" => "agent_message_chunk",
        "item/reasoning/summaryTextDelta" => "agent_thought_chunk",
        "item/started" | "item/completed" => {
            return tool(&p["item"], method == "item/completed", secret);
        }
        _ => return None,
    };
    Some(
        json!({"sessionUpdate":kind,"content":{"type":"text","text":p["delta"].as_str()?.replace(secret,"[redacted]")}}),
    )
}

pub(in crate::codex) fn tool(item: &Value, finished: bool, secret: &str) -> Option<Value> {
    let (kind, title) = match item["type"].as_str()? {
        "commandExecution" => ("execute", "Run shell command".to_owned()),
        "fileChange" => ("edit", "Edit files".to_owned()),
        "mcpToolCall" => (
            "other",
            format!("{} · {}", item["server"].as_str()?, item["tool"].as_str()?),
        ),
        "dynamicToolCall" | "collabToolCall" => ("other", item["tool"].as_str()?.to_owned()),
        "webSearch" => ("search", "Search the web".into()),
        _ => return None,
    };
    let status = if !finished {
        "in_progress"
    } else if matches!(
        item["status"].as_str(),
        Some("failed" | "declined" | "cancelled")
    ) || item["success"] == false
        || !item["error"].is_null()
    {
        "failed"
    } else {
        "completed"
    };
    let mut update = json!({"sessionUpdate":if finished {"tool_call_update"}else{"tool_call"},"toolCallId":item["id"].as_str()?,"kind":kind,"title":title.replace(secret,"[redacted]"),"status":status});
    if item["type"] == "fileChange" {
        update["locations"] = json!(
            item["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|change| change["path"].as_str())
                .map(|path| json!({"path":path.replace(secret,"[redacted]")}))
                .collect::<Vec<_>>()
        );
    }
    if finished
        && item["type"] == "commandExecution"
        && let Some(output) = item["aggregatedOutput"].as_str().filter(|s| !s.is_empty())
    {
        update["content"] = json!([{"type":"content","content":{"type":"text","text":output.replace(secret,"[redacted]")}}]);
    }
    Some(update)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_display_events_and_summary_text_reach_the_chat() {
        let p = json!({"delta":"share KEY","raw":"secret raw detail"});
        assert!(live("item/reasoning/textDelta", &p, "KEY").is_none());
        let result = live("item/reasoning/summaryTextDelta", &p, "KEY").unwrap();
        assert_eq!(result["sessionUpdate"], "agent_thought_chunk");
        assert_eq!(result["content"]["text"], "share [redacted]");
        let history = json!({"turns":[{"items":[{"type":"reasoning","summary":["public one","public two"],"content":["hidden"]},{"type":"commandExecution","id":"a","command":"hidden","status":"failed","aggregatedOutput":"Error KEY"}]}]});
        let frames = crate::codex::sessions::replay(&history, "chat", "KEY");
        let public = frames
            .iter()
            .map(|(_, v)| v.to_string())
            .collect::<String>();
        assert!(public.contains("public one") && public.contains("Error [redacted]"));
        assert!(!public.contains("hidden"));
    }
}
