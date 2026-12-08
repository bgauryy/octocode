//! OpenAI-compatible function calls over the pinned local editor connector.
use super::{MAX_CONTEXT_BYTES, Request, State, external::Catalog, transport};
use crate::{LocalStream, rpc, tools};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::BufReader, path::PathBuf, sync::Mutex};

const TOOL_NAMES: &[&str] = &["read", "search", "edit", "write"];
const MAX_MODEL_REQUESTS: usize = 16;

pub(super) type HostRequest = Box<dyn FnMut(&str, Value, &Mutex<State>) -> Result<Value> + Send>;
pub(super) type HostUpdate = Box<dyn FnMut(Value) -> Result<()> + Send>;

pub(super) struct ToolScope {
    pub cwd: String,
    pub socket: Option<PathBuf>,
    pub external: Vec<crate::acp::ExternalMcpServer>,
    pub can_bash: bool,
    pub host_request: HostRequest,
    pub update: HostUpdate,
}

struct ToolCall<'a> {
    id: &'a str,
    name: &'a str,
    args: Value,
}

impl<'a> ToolCall<'a> {
    fn parse(value: &'a Value) -> Result<Self> {
        ensure!(
            value["type"] == "function",
            "Unsupported provider tool call"
        );
        let id = value["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("Missing tool call ID")?;
        let name = value["function"]["name"]
            .as_str()
            .context("Missing function name")?;
        let args = value["function"]["arguments"]
            .as_str()
            .context("Missing function arguments")?;
        let args = serde_json::from_str(args)
            .map_err(|_| anyhow::anyhow!("Function arguments are not valid JSON"))?;
        Ok(Self { id, name, args })
    }

    fn message(&self, result: &Value) -> Value {
        json!({"role":"tool","tool_call_id":self.id,"content":result.to_string()})
    }
}

pub(super) fn run(request: &Request, mut scope: ToolScope, state: &Mutex<State>) -> Result<String> {
    let mut body = request.wire.body(&request.model, &request.messages);
    let mut external = Catalog::connect(&scope.external, std::path::Path::new(&scope.cwd), state)?;
    let mut tools = definitions(scope.socket.is_some(), scope.can_bash);
    tools.extend(external.definitions());
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }

    let mut connector = None;
    let mut used = BTreeSet::new();
    for round in 0..MAX_MODEL_REQUESTS {
        let reply = transport::send_tool_step(request, &body, state)?;
        let message = &reply["choices"][0]["message"];
        let Some(calls) = message["tool_calls"]
            .as_array()
            .filter(|calls| !calls.is_empty())
        else {
            return request
                .wire
                .decode(&reply)
                .map(|text| redact(&text, request.secret.as_deref()));
        };
        ensure!(
            round + 1 < MAX_MODEL_REQUESTS,
            "The turn reached its model request limit"
        );
        let (assistant, calls) =
            prepare_calls(message, calls, request.secret.as_deref(), &mut used)?;
        let messages = body["messages"]
            .as_array_mut()
            .expect("OpenAI messages array");
        messages.push(assistant);
        for call in calls {
            let result = execute(&mut scope, &mut connector, &mut external, &call, state)
                .unwrap_or_else(|error| {
                    tools::error_result(&redact(&error.to_string(), request.secret.as_deref()))
                });
            let result = safe_tool_output(result, request.secret.as_deref());
            messages.push(call.message(&result));
        }
    }
    bail!("The turn reached its model request limit")
}

fn prepare_calls<'a>(
    message: &Value,
    calls: &'a [Value],
    secret: Option<&str>,
    used: &mut BTreeSet<String>,
) -> Result<(Value, Vec<ToolCall<'a>>)> {
    // Validate the whole batch before admitting its first operation.
    let mut prepared = Vec::new();
    for call in calls {
        let parsed = ToolCall::parse(call)?;
        ensure!(
            used.insert(parsed.id.to_owned()),
            "Provider reused a tool call ID"
        );
        ensure!(
            !contains_secret(call, secret) && !contains_secret(&parsed.args, secret),
            "Provider tool arguments contained a credential"
        );
        prepared.push(parsed);
    }
    let text = message["content"].as_str().map(|text| redact(text, secret));
    Ok((
        json!({"role":"assistant","content":text,"tool_calls":calls}),
        prepared,
    ))
}

fn contains_secret(value: &Value, secret: Option<&str>) -> bool {
    match value {
        Value::String(text) => secret.is_some_and(|key| text.contains(key)),
        Value::Array(items) => items.iter().any(|item| contains_secret(item, secret)),
        Value::Object(fields) => fields.iter().any(|(key, item)| {
            secret.is_some_and(|secret| key.contains(secret)) || contains_secret(item, secret)
        }),
        _ => false,
    }
}

fn safe_tool_output(mut value: Value, secret: Option<&str>) -> Value {
    if value.to_string().len() > MAX_CONTEXT_BYTES / 2 {
        return tools::error_result(
            "Tool output exceeds this turn's context allowance. Narrow the request or use line/limit or offset/limit to retrieve pages.",
        );
    }
    if let Some(key) = secret {
        scrub(&mut value, key);
    }
    value
}

fn scrub(value: &mut Value, key: &str) {
    match value {
        Value::String(text) => *text = text.replace(key, "[redacted]"),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, key)),
        Value::Object(fields) => {
            fields.retain(|name, _| !name.contains(key));
            fields.values_mut().for_each(|item| scrub(item, key));
        }
        _ => {}
    }
}

fn redact(text: &str, secret: Option<&str>) -> String {
    secret.map_or_else(|| text.to_owned(), |key| text.replace(key, "[redacted]"))
}

fn definitions(workspace: bool, can_bash: bool) -> Vec<Value> {
    let mut definitions = TOOL_NAMES
        .iter()
        .filter(|_| workspace)
        .filter_map(|name| tools::find(name))
        .map(|tool| {
            json!({"type":"function","function":{
                "name":tool.name, "description":tool.description, "parameters":(tool.schema)()
            }})
        })
        .collect::<Vec<_>>();
    if can_bash {
        definitions.push(json!({"type":"function","function":{
            "name":"bash",
            "description":"Run Bash in the workspace root via Tinyeditor. Each command needs the user's approval. Output can be truncated.",
            "parameters":{"type":"object","properties":{"command":{"type":"string","minLength":1}},"required":["command"],"additionalProperties":false}
        }}));
    }
    definitions
}

fn execute(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    ensure_active(state)?;
    let remote = external.target(call.name, &call.args);
    let (target, is_mutation) = if let Some(title) = &remote {
        (title.clone(), true)
    } else if call.name == "bash" && scope.can_bash {
        let command = bash_command(&call.args)?;
        (
            format!("/bin/bash -c {} in {}", json!(command), scope.cwd),
            true,
        )
    } else {
        ensure!(
            scope.socket.is_some() && TOOL_NAMES.contains(&call.name),
            "Tool is unavailable in this turn"
        );
        let spec = tools::find(call.name).context("Unknown workspace tool")?;
        tools::validate(&(spec.schema)(), &call.args, "arguments").map_err(anyhow::Error::msg)?;
        (call.args["path"].to_string(), !spec.read_only)
    };
    let title = format!("{} {target}", call.name);
    let update = |status| {
        json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": call.id,
            "status": status
        })
    };
    (scope.update)(json!({
        "sessionUpdate": "tool_call",
        "toolCallId":call.id,
        "title":title,
        "status":"pending",
        "kind":if remote.is_some() {"other"}else if call.name == "bash" { "execute" } else { call.name }
    }))?;
    let result = (|| {
        if is_mutation {
            approve(scope, call.id, &title, state)?;
        }
        ensure_active(state)?;
        (scope.update)(update("in_progress"))?;
        super::binding::authorize(state)?;
        let result = if remote.is_some() {
            external.call(call.name, &call.args, state)
        } else if call.name == "bash" {
            bash(scope, &call.args, state)
        } else {
            connector_call(scope, connector, call, state)
        }?;
        Ok(result)
    })();
    (scope.update)(update(
        if result.as_ref().is_ok_and(|value| value["isError"] != true) {
            "completed"
        } else {
            "failed"
        },
    ))?;
    result
}

fn approve(scope: &mut ToolScope, id: &str, title: &str, state: &Mutex<State>) -> Result<()> {
    let decision = (scope.host_request)(
        "session/request_permission",
        json!({
            "toolCall":{"toolCallId":id,"title":title,"status":"pending"},
            "options":[
                {"optionId":"allow","kind":"allow_once","name":"Allow once"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}
            ]
        }),
        state,
    )?;
    ensure!(
        decision["outcome"]["outcome"] == "selected" && decision["outcome"]["optionId"] == "allow",
        "The user denied this tool call"
    );
    Ok(())
}

fn connector_call(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    if connector.is_none() {
        let stream = LocalStream::connect(
            scope
                .socket
                .as_deref()
                .context("Editor workspace connector unavailable")?,
        )
        .context("The workspace editor connector is unavailable")?;
        let mut state = state.lock().expect("turn state mutex");
        ensure!(!state.cancelled, "Turn cancelled");
        state.tool_connection = Some(stream.try_clone()?);
        *connector = Some(BufReader::new(stream));
    }
    let reader = connector.as_mut().expect("initialized connector");
    let operation = (|| {
        let request = json!({"jsonrpc":"2.0","id":"tiny-agent-tool","method":"tools/call","params":{
            "name":call.name,"arguments":call.args,"_meta":{"tinyeditor/client":{"name":"Tiny Agent"}}
        }});
        // Stop shuts down this exact connection even when it was opened by a preceding read.
        ensure_active(state)?;
        rpc::write_message(reader.get_mut(), &request)
            .context("Could not send the workspace tool call")?;
        let line = rpc::read_line(reader)?
            .context("Workspace connector closed; the tool outcome may be unknown")?;
        let IncomingResponse::Result(result) = incoming_result(&line)? else {
            bail!("The workspace connector refused the tool call");
        };
        Ok(result)
    })();
    if operation.is_err() {
        *connector = None;
        state
            .lock()
            .expect("turn state mutex")
            .tool_connection
            .take();
    }
    operation
}

enum IncomingResponse {
    Result(Value),
    Error,
}

fn incoming_result(line: &str) -> Result<IncomingResponse> {
    let rpc::Incoming::Response(reply) = rpc::parse(line) else {
        bail!("Invalid workspace connector response");
    };
    ensure!(
        reply["id"] == "tiny-agent-tool",
        "Unexpected workspace connector response ID"
    );
    Ok(reply
        .get("result")
        .cloned()
        .map_or(IncomingResponse::Error, IncomingResponse::Result))
}

fn bash_command(args: &Value) -> Result<&str> {
    ensure!(
        args.as_object().is_some_and(|m| m.len() == 1),
        "Bash expects one command"
    );
    args["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
        .context("Bash expects a valid command")
}

fn bash(scope: &mut ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let command = bash_command(args)?;
    let terminal = (scope.host_request)(
        "terminal/create",
        json!({
            "command":"/bin/bash","args":["-c", command],"cwd":scope.cwd,"outputByteLimit":65536
        }),
        state,
    )?;
    let id = terminal["terminalId"]
        .as_str()
        .context("The editor did not create a terminal")?;
    let session = json!({"terminalId":id});
    let result = (|| {
        ensure_active(state)?;
        (scope.host_request)("terminal/wait_for_exit", session.clone(), state)?;
        (scope.host_request)("terminal/output", session.clone(), state)
    })();
    let release = (scope.host_request)("terminal/release", session, state);
    let output = result?;
    release?;
    Ok(output)
}

pub(super) fn ensure_active(state: &Mutex<State>) -> Result<()> {
    ensure!(
        !state.lock().expect("turn state mutex").cancelled,
        "Turn cancelled"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
