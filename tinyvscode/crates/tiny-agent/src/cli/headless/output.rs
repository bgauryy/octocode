use super::{Credential, Event, Usage};
use serde_json::Value;

pub(super) fn decode(line: &str) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![Event::Detail(line.into())];
    };
    let mut events = Vec::new();
    if let Some(id) = v["session_id"]
        .as_str()
        .or(v["thread_id"].as_str())
        .or(v["conversation_id"].as_str())
        .or(v["sessionID"].as_str())
        .or(v["result"]["conversation_id"].as_str())
    {
        events.push(Event::Session(id.into()));
    }
    let kind = v["type"].as_str().or(v["event"].as_str()).unwrap_or("");
    let text = match kind {
        "assistant" => v["message"]["content"].as_array().map(|parts| {
            parts
                .iter()
                .filter(|p| p["type"] == "text")
                .filter_map(|p| p["text"].as_str())
                .collect::<String>()
        }),
        // OpenCode: each `text` part is one whole message.
        "text" if v["part"].is_object() => v["part"]["text"].as_str().map(str::to_owned),
        "item.completed" if v["item"]["type"] == "agent_message" => {
            v["item"]["text"].as_str().map(str::to_owned)
        }
        // Only reply steps: a step echoing the person's input or a tool's output is not reply.
        "step_update" if v["step_update"]["step_type"] == "agent_response" => {
            v["step_update"]["text_delta"].as_str().map(str::to_owned)
        }
        _ => None,
    };
    if let Some(text) = text.filter(|s| !s.is_empty()) {
        events.push(Event::Text(text));
    } else {
        events.push(Event::Detail(line.into()));
    }
    if let Some(step) = activity(&v, kind) {
        events.push(Event::Activity(step));
    }
    if let Some(usage) = usage(&v, kind) {
        events.push(Event::Usage(usage));
    }
    if let Some(credential) = credential(&v) {
        events.push(Event::Credential(credential));
    }
    if let Some(error) = failure(&v, kind) {
        events.push(Event::Error(error));
    }
    events
}

/// The turn's totals from the event that closes it: Claude's `result` (input spread over its
/// cache fields, plus `total_cost_usd`), Codex's `turn.completed` (OpenAI-style: `input`
/// includes the cached part), Antigravity's `result`.
fn usage(v: &Value, kind: &str) -> Option<Usage> {
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    match kind {
        // Claude: `modelUsage` sums every model the turn used, subagents included; `usage`
        // covers the main loop only (code.claude.com/docs/en/agent-sdk/cost-tracking).
        "result" if v["modelUsage"].is_object() => {
            let models = v["modelUsage"].as_object()?.values();
            let mut usage = Usage {
                cost_usd: v["total_cost_usd"].as_f64(),
                ..Usage::default()
            };
            for m in models {
                let cached = count(&m["cacheReadInputTokens"]);
                usage.input +=
                    count(&m["inputTokens"]) + count(&m["cacheCreationInputTokens"]) + cached;
                usage.cached += cached;
                usage.output += count(&m["outputTokens"]);
            }
            Some(usage)
        }
        "result" if v["usage"].is_object() => {
            let u = &v["usage"];
            // Claude names its fields in snake_case, Cursor in camelCase; both report the
            // cached part beside the rest of the prompt.
            let field = |snake: &str, camel: &str| count(&u[snake]).max(count(&u[camel]));
            let cached = field("cache_read_input_tokens", "cacheReadTokens");
            Some(Usage {
                input: field("input_tokens", "inputTokens")
                    + field("cache_creation_input_tokens", "cacheWriteTokens")
                    + cached,
                cached,
                output: field("output_tokens", "outputTokens"),
                cost_usd: v["total_cost_usd"].as_f64(),
            })
        }
        "result" if v["result"]["usage"].is_object() => {
            let u = &v["result"]["usage"];
            Some(Usage {
                input: count(&u["input_tokens"]),
                cached: count(&u["cache_read_tokens"]),
                output: count(&u["output_tokens"]),
                cost_usd: None,
            })
        }
        // OpenCode: one `step_finish` per model step, each with that step's tokens (the cached
        // part reported beside the rest) and cost; the session adds the steps up.
        "step_finish" if v["part"]["tokens"].is_object() => {
            let t = &v["part"]["tokens"];
            let cached = count(&t["cache"]["read"]);
            Some(Usage {
                input: count(&t["input"]) + count(&t["cache"]["write"]) + cached,
                cached,
                output: count(&t["output"]) + count(&t["reasoning"]),
                cost_usd: v["part"]["cost"].as_f64(),
            })
        }
        "turn.completed" if v["usage"].is_object() => {
            let u = &v["usage"];
            Some(Usage {
                input: count(&u["input_tokens"]),
                cached: count(&u["cached_input_tokens"]),
                output: count(&u["output_tokens"]),
                cost_usd: None,
            })
        }
        _ => None,
    }
}

/// The credential named on Claude's or Cursor's init event (`apiKeySource`): Claude says
/// `none` for a plan sign-in and names the key otherwise; Cursor says `login`, `env` or `flag`.
fn credential(v: &Value) -> Option<Credential> {
    if v["type"] != "system" || v["subtype"] != "init" {
        return None;
    }
    Some(match v["apiKeySource"].as_str()? {
        "none" | "login" => Credential::SignIn,
        _ => Credential::ApiKey,
    })
}

/// What went wrong, when this line says the turn failed or was refused something.
fn failure(v: &Value, kind: &str) -> Option<String> {
    const UNSAID: &str = "The CLI reported an error; see the execution details.";
    let said = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    if v["is_error"] == true {
        // Claude's error results carry `errors: [..]` instead of a `result` string.
        let errors: Vec<&str> = v["errors"]
            .as_array()
            .map(|all| all.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let listed = (!errors.is_empty()).then(|| errors.join("\n"));
        return Some(
            said(&v["result"])
                .or(listed)
                .unwrap_or_else(|| UNSAID.into()),
        );
    }
    match kind {
        // Codex also sends `error` for retries it recovers from; a failed turn ends with
        // `turn.failed`, so only that one fails the turn.
        // OpenCode: `{"type":"error","sessionID":…,"error":{"name":…,"data":{"message":…}}}`.
        "error" if v.get("sessionID").is_some() => Some(
            said(&v["error"]["data"]["message"])
                .or_else(|| said(&v["error"]["message"]))
                .or_else(|| said(&v["error"]["name"]))
                .unwrap_or_else(|| UNSAID.into()),
        ),
        "turn.failed" => Some(said(&v["error"]["message"]).unwrap_or_else(|| UNSAID.into())),
        // Antigravity: any status but SUCCESS (ERROR, CANCELED, INVALID, INTERRUPTED).
        "result"
            if v["result"]["status"]
                .as_str()
                .is_some_and(|s| s != "SUCCESS") =>
        {
            Some(said(&v["result"]["error"]).unwrap_or_else(|| {
                format!(
                    "Antigravity ended the turn: {}",
                    v["result"]["status"].as_str().unwrap_or("")
                )
            }))
        }
        // Claude ran, but its permission settings refused some tools.
        "result" => {
            let denied: Vec<&str> = v["permission_denials"]
                .as_array()?
                .iter()
                .filter_map(|d| d["tool_name"].as_str())
                .collect();
            (!denied.is_empty()).then(|| {
                format!(
                    "Not allowed by Claude's permission settings: {}. Allow them in Claude's \
                     settings or permission mode.",
                    denied.join(", ")
                )
            })
        }
        _ => None,
    }
}

/// What a vendor's stream says it started doing: a tool, a command or an edit.
fn activity(v: &Value, kind: &str) -> Option<String> {
    let step = match kind {
        "assistant" => v["message"]["content"]
            .as_array()?
            .iter()
            .find(|part| part["type"] == "tool_use")?["name"]
            .as_str()?
            .to_owned(),
        "item.started" => match v["item"]["type"].as_str()? {
            "command_execution" => format!(
                "Running {}",
                v["item"]["command"].as_str().unwrap_or("a command")
            ),
            "file_change" => "Editing files".to_owned(),
            "mcp_tool_call" => v["item"]["tool"].as_str()?.to_owned(),
            "web_search" => "Searching the web".to_owned(),
            "agent_message" | "reasoning" => return None,
            other => other.replace('_', " "),
        },
        "step_update"
            if v["step_update"]["step_type"] == "tool" && v["step_update"]["state"] == "ACTIVE" =>
        {
            v["step_update"]["tool_name"].as_str()?.to_owned()
        }
        // OpenCode reports a tool once it ran: `{"type":"tool_use","part":{"tool":…}}`.
        "tool_use" => v["part"]["tool"].as_str()?.to_owned(),
        "tool_call" if v["subtype"] == "started" => {
            let (kind, call) = v["tool_call"].as_object()?.iter().next()?;
            match call["args"]["toolName"].as_str() {
                Some(tool) if kind == "mcpToolCall" => tool.to_owned(),
                _ => kind.trim_end_matches("ToolCall").to_owned(),
            }
        }
        _ => return None,
    };
    let step = step.lines().next().unwrap_or_default().trim();
    (!step.is_empty()).then(|| step.chars().take(80).collect())
}

/// Turns one CLI's stream into reply text. A CLI sends a turn as several messages (text, a
/// tool, more text); each new message starts a new paragraph, while the pieces of one
/// streamed message join as they came.
#[derive(Default)]
pub(super) struct Decoder {
    partial: bool,
    wrote: bool,
    boundary: bool,
    /// The Antigravity reply step text last came from.
    step: Option<u64>,
}
impl Decoder {
    pub(super) fn line(&mut self, line: &str) -> Vec<Event> {
        let value: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        let event = &value["event"];
        if value["type"] == "stream_event" {
            if event["delta"]["type"] == "text_delta"
                && let Some(text) = event["delta"]["text"].as_str()
            {
                self.partial = true;
                return vec![Event::Text(self.join(text, false))];
            }
            if event["type"] == "message_start" || event["type"] == "content_block_start" {
                self.boundary = true;
            }
        }
        let mut events = decode(line);
        if value["type"] == "assistant" && std::mem::take(&mut self.partial) {
            events.retain(|event| !matches!(event, Event::Text(_)));
        }
        let update = &value["step_update"];
        if update["step_type"] == "agent_response"
            && let Some(index) = update["step_index"].as_u64()
            && self.step.replace(index) != Some(index)
        {
            self.boundary = true;
        }
        // Antigravity's step deltas are pieces of one message.
        let piece = value["event"] == "step_update";
        events
            .into_iter()
            .map(|event| match event {
                Event::Text(text) => Event::Text(self.join(&text, !piece)),
                other => other,
            })
            .collect()
    }

    /// `text` as it lands in the reply: after a paragraph break when it starts a new message
    /// and something was written before it.
    fn join(&mut self, text: &str, whole: bool) -> String {
        let new_paragraph = self.wrote && (whole || self.boundary);
        self.wrote = true;
        self.boundary = false;
        if new_paragraph {
            format!("\n\n{}", text.trim_start())
        } else {
            text.to_owned()
        }
    }
}
