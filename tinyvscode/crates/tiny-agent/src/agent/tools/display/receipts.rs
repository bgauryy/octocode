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
        "read" | "edit" | "write" | "open" | "search" | "ocr" | "diagnostics" | "lsp" => {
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
    if call.name == "bash"
        && let Some(command) = label(&args["command"])
    {
        out.push(("command".to_owned(), json!(super::redact::command(command))));
    }
    if (call.name == "mcp" && args["type"] == "call")
        && let Some(arguments) = args.get("arguments")
    {
        out.push(("arguments".to_owned(), super::redact::arguments(arguments)));
    }
    if call.name.starts_with("mcp__") || call.name.starts_with("plugin__") {
        for (key, value) in args.as_object().into_iter().flatten() {
            let shown = if super::redact::secret_name(key) {
                json!("[redacted]")
            } else {
                super::redact::arguments(value)
            };
            out.push((key.clone(), shown));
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
        "ocr" => {
            let rows = value["content"].as_array()?;
            let head: Value = serde_json::from_str(rows.first()?["text"].as_str()?).ok()?;
            let wrapped = rows.get(1)?["text"].as_str()?;
            let start = wrapped.find('\n')? + 1;
            let end = wrapped.find("</untrusted_content>")?;
            let recognized: Value = serde_json::from_str(wrapped[start..end].trim()).ok()?;
            let mut text = format!(
                "Engine: {} · languages: {}\nLines {}–{} of {}\n",
                head["engine"].as_str()?,
                head["languages"],
                head["offset"].as_u64()? + 1,
                head["offset"].as_u64()? + head["lines"].as_u64()?,
                head["totalLines"]
            );
            for line in recognized["lines"].as_array()? {
                text.push_str(line["text"].as_str()?);
                text.push('\n');
            }
            if head.get("nextOffset").is_some() {
                text.push_str("More lines available; continue with the returned snapshot.\n");
            }
            Some(content(&text))
        }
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
#[path = "receipts_tests.rs"]
mod tests;
