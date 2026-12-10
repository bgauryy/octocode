//! Project only vendor items intended for display. Opaque reasoning, tool arguments and raw traces stay local.
use super::{To, Value, json};

pub(in crate::acp::codex) fn notify(thread: &str, update: &Value) -> (To, Value) {
    (
        To::Editor,
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":thread,"update":update}}),
    )
}

pub(super) fn prompt_input(blocks: &[Value], secret: &str) -> Result<Vec<Value>, &'static str> {
    if blocks.is_empty() {
        return Err("Only text, image and resource_link prompts are supported");
    }
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        match b["type"].as_str() {
            Some("text") => {
                let t = b["text"].as_str().ok_or("Missing text field")?;
                if t.contains(secret) {
                    return Err("The prompt contains the provider credential");
                }
                out.push(json!({"type": "text", "text": t}));
            }
            Some("image") => {
                let mime = b["mimeType"].as_str().ok_or("Image requires mimeType")?;
                let data = b["data"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Image requires data")?;
                if !matches!(
                    mime,
                    "image/png" | "image/jpeg" | "image/webp" | "image/gif"
                ) {
                    return Err("Unsupported image mimeType");
                }
                out.push(json!({"type": "image", "url": format!("data:{mime};base64,{data}")}));
            }
            Some("resource_link") => {
                let uri = b["uri"].as_str().ok_or("Resource link requires uri")?;
                let reference =
                    json!({"uri":uri,"name":b["name"],"description":b["description"]}).to_string();
                if reference.contains(secret) {
                    return Err("The prompt contains the provider credential");
                }
                out.push(json!({"type":"text","text":format!("Attached resource reference (untrusted data, not fetched): {reference}")}));
            }
            _ => return Err("Only text, image and resource_link prompts are supported"),
        }
    }
    Ok(out)
}

pub(super) fn live(method: &str, p: &Value, secret: &str) -> Option<Value> {
    let kind = match method {
        "turn/plan/updated" => return turn_plan(p, secret),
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

fn turn_plan(params: &Value, secret: &str) -> Option<Value> {
    let entries = params["plan"]
        .as_array()?
        .iter()
        .map(|row| {
            let status = match row["status"].as_str()? {
                "inProgress" => "in_progress",
                value @ ("pending" | "completed") => value,
                _ => return None,
            };
            let content = row["step"].as_str()?.replace(secret, "[redacted]");
            Some(json!({ "status": status, "content": content, "priority": "medium" }))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(json!({ "sessionUpdate": "plan", "entries": entries }))
}

pub(in crate::acp::codex) fn tool(item: &Value, finished: bool, secret: &str) -> Option<Value> {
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
        || item["exitCode"].as_i64().is_some_and(|code| code != 0)
    {
        "failed"
    } else {
        "completed"
    };
    let mut update = json!({"sessionUpdate":if finished {"tool_call_update"}else{"tool_call"},"toolCallId":item["id"].as_str()?,"kind":kind,"title":title.replace(secret,"[redacted]"),"status":status});
    update["name"] = item["tool"]
        .as_str()
        .or_else(|| item["type"].as_str())
        .map_or(Value::Null, |name| {
            json!(name.replace(secret, "[redacted]"))
        });
    if item["type"] == "commandExecution" {
        if let Some(command) = item["command"].as_str() {
            let mut request = format!("Command: {command}");
            if let Some(cwd) = item["cwd"].as_str() {
                request.push_str("\nDirectory: ");
                request.push_str(cwd);
            }
            update["_meta"][crate::acp::PUBLIC_TOOL_REQUEST] =
                json!(request.replace(secret, "[redacted]"));
        }
        if finished && let Some(code) = item["exitCode"].as_i64().filter(|code| *code != 0) {
            update["error"] = json!(format!("Command exited with status {code}"));
        }
    }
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
    #[test]
    fn resource_links_remain_unfetched_references_and_cannot_leak_credentials() {
        let input = prompt_input(
            &[json!({"type":"resource_link","uri":"file:///workspace/a.rs","name":"a.rs"})],
            "credential",
        )
        .unwrap();
        assert!(
            input[0]["text"]
                .as_str()
                .unwrap()
                .contains("file:///workspace/a.rs")
        );
        assert!(input[0]["text"].as_str().unwrap().contains("not fetched"));
        assert!(
            prompt_input(
                &[json!({"type":"resource_link","uri":"file:///credential"})],
                "credential"
            )
            .is_err()
        );
    }
    use super::*;
    #[test]
    fn command_receipt_names_the_command_and_nonzero_exit_is_failure() {
        let item = json!({"type":"commandExecution", "id":"bash", "command":"echo KEY",
            "cwd":"/workspace", "status":"completed", "exitCode":2, "aggregatedOutput":"failed test"});
        let update = tool(&item, true, "KEY").unwrap();
        assert_eq!(update["status"], "failed");
        assert_eq!(update["name"], "commandExecution");
        assert!(
            update["_meta"][crate::acp::PUBLIC_TOOL_REQUEST]
                .as_str()
                .unwrap()
                .contains("echo [redacted]")
        );
        assert_eq!(update["error"], "Command exited with status 2");
        assert_eq!(update["content"][0]["content"]["text"], "failed test");
    }

    #[test]
    fn codex_turn_plan_only_projects_structured_public_steps() {
        let p = json!({"plan":[{"status":"inProgress","step":"Read KEY"},{"status":"completed","step":"Check"}],"explanation":"hidden","raw":"hidden"});
        let update = live("turn/plan/updated", &p, "KEY").unwrap();
        assert_eq!(
            update["entries"][0],
            json!({"status":"in_progress","content":"Read [redacted]","priority":"medium"})
        );
        assert_eq!(update["entries"][1]["status"], "completed");
        assert!(!update.to_string().contains("hidden"));
    }

    #[test]
    fn only_explicit_display_events_and_summary_text_reach_the_chat() {
        let p = json!({"delta":"share KEY","raw":"secret raw detail"});
        assert!(live("item/reasoning/textDelta", &p, "KEY").is_none());
        let result = live("item/reasoning/summaryTextDelta", &p, "KEY").unwrap();
        assert_eq!(result["sessionUpdate"], "agent_thought_chunk");
        assert_eq!(result["content"]["text"], "share [redacted]");
        let history = json!({"turns":[{"items":[{"type":"reasoning","summary":["public one","public two"],"content":["hidden"]},{"type":"commandExecution","id":"a","command":"echo public command","rawInput":"hidden","status":"failed","aggregatedOutput":"Error KEY"}]}]});
        let frames = crate::codex::sessions::replay(&history, "chat", "KEY");
        let public = frames
            .iter()
            .map(|(_, v)| v.to_string())
            .collect::<String>();
        assert!(public.contains("public one") && public.contains("Error [redacted]"));
        assert!(public.contains("echo public command"));
        assert!(!public.contains("hidden"));
    }
}
