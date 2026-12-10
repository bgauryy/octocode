//! Public projections use known argument and result fields. Approval dialogs retain the exact proposal.
use super::{ToolCall, Value, json};

fn label(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
}

fn public_uri(value: &Value) -> Option<String> {
    let mut uri = url::Url::parse(label(value)?).ok()?;
    if uri.cannot_be_a_base() {
        return None;
    }
    let _ = uri.set_username("");
    let _ = uri.set_password(None);
    uri.set_query(None);
    uri.set_fragment(None);
    Some(uri.into())
}

/// The public projection of a call's arguments: known non-secret fields verbatim, and only the
/// byte size of free text (file contents, commands, queries) that may carry private data.
fn public_fields(call: &ToolCall<'_>) -> Vec<(String, Value)> {
    let args = &call.args;
    let mut out = Vec::new();
    let fields: &[&str] = match call.name {
        "read" | "edit" | "write" | "open" | "search" | "diagnostics" | "lsp" => {
            &["path", "action", "severity"]
        }
        "activate_skill" | "read_skill_file" => &["id", "path"],
        "ask" => &["title", "question"],
        "mcp" => &["type", "server", "tool"],
        "codemod" => &["runtime", "wasmPath"],
        "bash" => &["action", "terminalId"],
        "memory" => &["action", "id", "kind", "topic", "query", "path"],
        "a2a" => &["action", "to", "kind", "taskAction", "taskId", "outcome"],
        _ => &[],
    };
    for key in fields {
        if let Some(text) = label(&args[key]) {
            out.push(((*key).to_owned(), json!(text)));
        }
    }
    if call.name == "swarm"
        && let Some(workers) = args["workers"].as_array()
    {
        out.push(("workers".to_owned(), json!(workers.len())));
    }
    if call.name.starts_with("skl__") {
        for key in ["uri", "resource"] {
            if let Some(uri) = public_uri(&args[key]) {
                out.push((key.to_owned(), json!(uri)));
            }
        }
    }
    if !call.name.starts_with("mcp__") && !call.name.starts_with("plugin__") {
        for key in ["line", "column", "offset", "limit", "waitMs"] {
            if let Some(n) = args[key].as_u64() {
                out.push((key.to_owned(), json!(n)));
            }
        }
    }
    let sizes: &[&str] = match call.name {
        "edit" => &["oldText", "newText"],
        "write" => &["content"],
        "bash" => &["command"],
        "search" => &["text"],
        "codemod" => &["source", "wasmBase64"],
        "compact" => &["summary"],
        "mcp" | "lsp" => &["query"],
        _ => &[],
    };
    for key in sizes {
        if let Some(value) = args[key].as_str() {
            out.push(((*key).to_owned(), json!(format!("{} bytes", value.len()))));
        }
    }
    out
}

pub(super) fn request(call: &ToolCall<'_>) -> Option<String> {
    let mut lines: Vec<String> = public_fields(call)
        .into_iter()
        .map(|(key, value)| match value {
            Value::String(text) => format!("{key}  {text}"),
            other => format!("{key}  {other}"),
        })
        .collect();
    if lines.is_empty() {
        let count = call.args.as_object()?.len();
        if count == 0 {
            lines.push("No parameters".to_owned());
        } else {
            lines.push(format!(
                "{count} supplied parameter{}",
                if count == 1 { "" } else { "s" }
            ));
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// ACP `rawInput` for the opening `tool_call`: the same public projection as an object.
pub(super) fn raw_input(call: &ToolCall<'_>) -> Value {
    Value::Object(public_fields(call).into_iter().collect())
}

fn content(text: &str) -> Value {
    json!([{"type":"content","content":{"type":"text","text":text}}])
}

pub(super) fn skill(call: &ToolCall<'_>, value: &Value) -> Option<Value> {
    let parsed;
    let row = if call.name.starts_with("skl__") || call.name == "mcp" {
        value
    } else {
        parsed = serde_json::from_str::<Value>(value["content"][0]["text"].as_str()?).ok()?;
        &parsed
    };
    let mut lines = Vec::new();
    for key in ["server", "id", "path", "encoding"] {
        if let Some(text) = label(&row[key]) {
            lines.push(format!("{key}  {text}"));
        }
    }
    for key in ["revision", "sha256", "page_sha256"] {
        if let Some(digest) = row[key].as_str() {
            let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
            if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                lines.push(format!("{key}  {digest}"));
            }
        }
    }
    for key in ["uri", "skillUri"] {
        if let Some(uri) = public_uri(&row[key]) {
            lines.push(format!("{key}  {uri}"));
        }
    }
    for key in ["offset", "size", "total_bytes", "nextOffset", "next_offset"] {
        if let Some(n) = row[key].as_u64() {
            lines.push(format!("{key}  {n}"));
        }
    }
    if let Some(skills) = row["skills"].as_array() {
        lines.push(format!("{} skills on this page", skills.len()));
        for item in skills {
            if let Some(id) = label(&item["id"])
                .map(str::to_owned)
                .or_else(|| public_uri(&item["uri"]))
            {
                lines.push(id);
            }
        }
    }
    (!lines.is_empty()).then(|| content(&lines.join("\n")))
}

pub(super) fn structured(call: &ToolCall<'_>, value: &Value) -> Option<Value> {
    match call.name {
        "bash" => {
            let output = value["output"].as_str()?;
            let mut sections = Vec::new();
            if let Some(code) = value["exitStatus"]["exitCode"].as_i64() {
                sections.push(format!("Exit code {code}"));
            }
            if let Some(signal) = value["exitStatus"]["signal"].as_str() {
                sections.push(format!("Terminated by {signal}"));
            }
            if sections.is_empty() {
                match (label(&value["status"]), label(&value["terminalId"])) {
                    (Some("running"), Some(tid)) => sections.push(format!("Running ({tid})")),
                    (Some("running"), None) => sections.push("Running".to_owned()),
                    (Some("killed"), Some(tid)) => sections.push(format!("Stopped ({tid})")),
                    (Some("killed"), None) => sections.push("Stopped".to_owned()),
                    _ => sections.push("Command exit status unavailable".into()),
                }
            }
            if value["truncated"] == true {
                sections.push("Terminal output was truncated".to_owned());
            }
            if let Some(warning) = value["cleanupWarning"].as_str() {
                sections.push(warning.to_owned());
            }
            if !output.is_empty() {
                sections.push(output.to_owned());
            }
            (!sections.is_empty()).then(|| content(&sections.join("\n")))
        }
        "mcp" if call.args["type"] == "list" => {
            let servers = value["servers"].as_array();
            let tools = value["tools"].as_array();
            let entries = servers.or(tools)?;
            let kind = if servers.is_some() { "server" } else { "name" };
            let mut lines = vec![format!("{} on this page", entries.len())];
            lines.extend(
                entries
                    .iter()
                    .filter_map(|entry| label(&entry[kind]).map(str::to_owned)),
            );
            Some(content(&lines.join("\n")))
        }
        "compact" => {
            let (before, after) = (
                value["beforeBytes"].as_u64()?,
                value["afterBytes"].as_u64()?,
            );
            Some(content(&format!("Context  {before} → {after} bytes")))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ToolCall, finished, tool};
    use serde_json::json;

    #[test]
    fn public_receipts_exclude_private_arguments_and_skill_bytes() {
        for (name, args) in [
            ("write", json!({"path":"a.rs","content":"secret"})),
            (
                "edit",
                json!({"path":"b.rs","oldText":"secret","newText":"new secret"}),
            ),
            ("bash", json!({"command":"export TOKEN=secret"})),
            ("codemod", json!({"runtime":"python","source":"secret"})),
            ("mcp__some_tool", json!({"apiKey":"secret"})),
        ] {
            let call = ToolCall {
                id: "c",
                name,
                args,
            };
            let receipt = tool(&call, "pending");
            assert!(receipt["_meta"][crate::acp::PUBLIC_TOOL_REQUEST].is_string());
            assert!(receipt["rawInput"].is_object());
            assert!(!receipt.to_string().contains("secret"));
            let denied = finished(
                &call,
                &Err(anyhow::anyhow!("The user denied this tool call")),
                true,
                None,
            );
            assert_eq!(denied["status"], "failed");
            assert!(!denied.to_string().contains("secret"));
        }
        let digest = "a".repeat(64);
        let call = ToolCall {
            id: "c",
            name: "activate_skill",
            args: json!({"id":"workspace/qa"}),
        };
        let result = Ok(
            json!({"content":[{"type":"text","text":json!({"id":"workspace/qa","path":"skills/qa/SKILL.md","sha256":digest,"instructions":"secret body"}).to_string()}]}),
        );
        let got = finished(&call, &result, false, None).to_string();
        assert!(got.contains(&digest) && got.contains("skills/qa/SKILL.md"));
        assert!(!got.contains("secret"));
        let remote = ToolCall {
            id: "c",
            name: "skl__sample",
            args: json!({"uri":"https://user:pass@example.test/skills/a/SKILL.md?token=secret#private"}),
        };
        let public=finished(&remote,&Ok(json!({"uri":remote.args["uri"],"untrustedContent":"private body","revision":format!("sha256:{digest}")})),false,None).to_string();
        assert!(public.contains("example.test/skills/a/SKILL.md") && public.contains(&digest));
        for private in ["secret", "user:pass", "private"] {
            assert!(!public.contains(private));
        }
    }

    #[test]
    fn failed_terminal_retains_display_output_and_exit_status() {
        let call = ToolCall {
            id: "c",
            name: "bash",
            args: json!({"command":"false"}),
        };
        let event = finished(
            &call,
            &Ok(
                json!({"isError":true,"exitStatus":{"exitCode":3},"output":"fixture error","truncated":true}),
            ),
            true,
            None,
        );
        assert_eq!(event["status"], "failed");
        let public = event["content"][0]["content"]["text"].as_str().unwrap();
        assert!(
            public.contains("Exit code 3")
                && public.contains("truncated")
                && public.contains("fixture error")
        );
    }

    #[test]
    fn async_bash_receipts_report_running_and_stopped_without_unavailable_status() {
        let poll_call = ToolCall {
            id: "p1",
            name: "bash",
            args: json!({"action":"poll","terminalId":"term-7","waitMs":2500}),
        };
        let pending = tool(&poll_call, "pending");
        let req_text = pending["_meta"][crate::acp::PUBLIC_TOOL_REQUEST]
            .as_str()
            .unwrap();
        assert!(req_text.contains("action  poll"));
        assert!(req_text.contains("terminalId  term-7"));
        assert!(req_text.contains("waitMs  2500"));

        let running_ev = finished(
            &poll_call,
            &Ok(json!({"terminalId":"term-7","status":"running","output":"building..."})),
            true,
            None,
        );
        let running_txt = running_ev["content"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(running_txt.contains("Running (term-7)"));
        assert!(running_txt.contains("building..."));
        assert!(!running_txt.contains("unavailable"));

        let kill_call = ToolCall {
            id: "k1",
            name: "bash",
            args: json!({"action":"kill","terminalId":"term-7"}),
        };
        let killed_ev = finished(
            &kill_call,
            &Ok(json!({"terminalId":"term-7","status":"killed","output":""})),
            true,
            None,
        );
        let killed_txt = killed_ev["content"][0]["content"]["text"].as_str().unwrap();
        assert_eq!(killed_txt, "Stopped (term-7)");
    }
}
