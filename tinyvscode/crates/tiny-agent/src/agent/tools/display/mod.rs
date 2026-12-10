//! Only compact, public tool metadata belongs in conversation cards. Consent uses the full proposal.
mod diff;
mod receipts;
mod redact;
use super::{ToolCall, Value, json};
pub(in crate::agent) use diff::Texts;

/// One-line public summary of a call (its request receipt), for a swarm worker's trail.
pub(super) fn summary(call: &ToolCall<'_>) -> String {
    receipts::request(call)
        .map(|text| {
            text.lines()
                .map(|line| line.replacen("  ", " ", 1))
                .collect::<Vec<_>>()
                .join(" · ")
        })
        .unwrap_or_default()
}

/// Learns file text from complete `read` pages and adds ACP `diff` content to a completed
/// `edit` / `write` card (credential redacted), keeping its existing text line.
pub(super) fn observe(
    call: &ToolCall<'_>,
    result: &super::Result<Value>,
    cwd: &str,
    key: Option<&str>,
    state: &std::sync::Mutex<super::State>,
    update: &mut Value,
) {
    let Ok(value) = result else {
        return;
    };
    let mut state = state.lock().expect("turn state mutex");
    if call.name == "read" && value["isError"] != true {
        state.texts.observe_read(value);
        return;
    }
    if update["status"] != "completed" || !matches!(call.name, "edit" | "write") {
        return;
    }
    let Some(mut items) = diff::applied(call.name, &call.args, value, cwd, &mut state.texts) else {
        return;
    };
    if let Some(key) = key {
        for item in &mut items {
            super::scrub(item, key);
        }
    }
    match update["content"].as_array_mut() {
        Some(content) => content.extend(items),
        None => update["content"] = Value::Array(items),
    }
}

pub(super) fn presentation<'a>(call: &ToolCall<'a>) -> (&'static str, &'a str) {
    match call.name {
        "mcp" if call.args["type"] == "list" => ("search", "List MCP"),
        "mcp" => ("other", "Call MCP tool"),
        "codemod" => ("execute", "Run codemod"),
        "read" => ("read", "Read file"),
        "ocr" => ("read", "Extract image text"),
        "context" => ("read", "Inspect workspace context"),
        "edit" => ("edit", "Edit file"),
        "write" => ("edit", "Write file"),
        "search" => ("search", "Search workspace"),
        "debug" => ("execute", "Inspect or control debugger"),
        "lsp" => ("read", "Query language server"),
        "bash" if call.args["action"] == "start" => ("execute", "Start background command"),
        "bash" if call.args["action"] == "poll" => ("execute", "Poll background command"),
        "bash" if call.args["action"] == "kill" => ("execute", "Stop background command"),
        "bash" => ("execute", "Run shell command"),
        "memory" if matches!(call.args["action"].as_str(), Some("search" | "list")) => {
            ("search", "Query repo memory")
        }
        "memory" => ("edit", "Update repo memory"),
        "a2a" if super::a2a_tool::is_read_only(&call.args) => ("search", "Inspect A2A peers"),
        "a2a" => ("other", "Coordinate A2A peers"),
        "swarm" => ("other", "Run subagent swarm"),
        "compact" => ("other", "Compact conversation"),
        "list_skills" => ("read", "List available skills"),
        "activate_skill" => ("read", "Activate skill"),
        "read_skill_file" => ("read", "Read skill resource"),
        "ask" => ("other", "Ask user"),
        name => ("other", name),
    }
}

pub(super) fn tool(call: &ToolCall<'_>, status: &str) -> Value {
    let (kind, title) = presentation(call);
    let mut event = json!({"sessionUpdate":if status=="pending" {"tool_call"}else{"tool_call_update"}, "toolCallId": call.id,"name":call.name,"title":title,"kind":kind,"status":status});
    if status == "pending" {
        event["rawInput"] = receipts::raw_input(call);
    }
    if let Some(request) = receipts::request(call) {
        event["_meta"][crate::acp::PUBLIC_TOOL_REQUEST] = json!(request);
    }
    if call.name == "ask"
        && let Some(heading) = call.args["title"].as_str().filter(|s| !s.is_empty())
    {
        event["title"] = json!(format!("Ask user · {heading}"));
    }
    if matches!(call.name, "activate_skill" | "read_skill_file")
        && let Some(id) = call.args["id"].as_str()
    {
        event["title"] = json!(format!("{title} · {id}"));
    }
    if matches!(call.name, "read" | "edit" | "write" | "lsp" | "ocr")
        && let Some(path) = call.args["path"].as_str()
    {
        event["locations"] = json!([{"path":path}]);
        if let Some(line) = call.args["line"].as_u64() {
            event["locations"][0]["line"] = json!(line);
        }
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
        Err(err) => {
            // Standard ACP `content` carries the reason to every client; `error` stays for
            // the outcome parser of this crate's own client.
            let text = super::redact(&err.to_string(), key);
            update["content"] = json!([{"type":"content","content":{"type":"text","text":text}}]);
            update["error"] = json!(text);
        }
        Ok(value) if success && (!visible || call.name == "list_skills") => {
            if let Some(receipt) = receipts::skill(call, value) {
                update["content"] = receipt;
            }
        }
        Ok(value) if visible => {
            let blocks: Vec<_> = value["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|part| match part["type"].as_str() {
                    Some("text") => part["text"]
                        .as_str()
                        .map(|text| json!({"type":"content","content":{"type":"text","text":text}})),
                    Some("image") => {
                        let mime = part["mimeType"].as_str().unwrap_or("image");
                        Some(json!({"type":"content","content":{"type":"text","text":format!("[Image output · {mime}]")}}))
                    }
                    _ => None,
                })
                .collect();
            if !blocks.is_empty() {
                update["content"] = Value::Array(blocks);
            } else if let Some(receipt) = receipts::structured(call, value) {
                update["content"] = receipt;
            }
        }
        _ => {}
    }
    update
}

pub(super) fn omit_skill_bodies(results: &mut [(Value, Value)]) -> bool {
    // Remote skill instructions are verified and approved for this turn. A resumed chat
    // keeps the origin and revision receipt, and must approve a fresh read for the bytes.
    let mut omitted = false;
    for (raw, result) in results {
        let Some(name) = raw["function"]["name"].as_str() else {
            continue;
        };
        omitted |= super::skill_receipt::strip(name, result);
    }
    omitted
}

pub(super) use crate::rpc::contains_secret;
