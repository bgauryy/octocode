//! Provider function calls over the pinned local editor connector.
use super::{MAX_CONTEXT_BYTES, Request, State, external::Catalog, transport};
use crate::{LocalStream, rpc, tools};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::BufReader, path::PathBuf, sync::Mutex};

mod connector;
mod display;
mod terminal;
use terminal::{bash, bash_command};
mod extensions;
use connector::connector_call;
use display::contains_secret;

const MAX_MODEL_REQUESTS: usize = 16;

pub(super) type HostRequest = Box<dyn FnMut(&str, Value, &Mutex<State>) -> Result<Value> + Send>;
pub(super) type HostUpdate = Box<dyn FnMut(Value) -> Result<()> + Send>;

pub(super) struct ToolScope {
    pub harness: Option<std::sync::Arc<super::HarnessConfig>>,
    pub cwd: String,
    pub socket: Option<PathBuf>,
    pub external: Vec<crate::acp::ExternalMcpServer>,
    pub can_bash: bool,
    pub host_request: HostRequest,
    pub update: HostUpdate,
}

impl ToolScope {
    fn catalog(&mut self, trusted: bool, state: &Mutex<State>) -> Result<Catalog> {
        let http_servers = self
            .harness
            .as_ref()
            .filter(|_| self.socket.is_some() || !self.external.is_empty())
            .map_or(&[][..], |h| h.http_servers.as_slice());
        let mut external = Catalog::connect(
            &self.external,
            http_servers,
            std::path::Path::new(&self.cwd),
            state,
        )?;
        if trusted {
            external.discover_workspace(std::path::Path::new(&self.cwd), &mut self.update)?;
        }
        Ok(external)
    }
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
        let mut args: Value = serde_json::from_str(args)
            .map_err(|_| anyhow::anyhow!("Function arguments are not valid JSON"))?;
        if name == "write" && args.is_object() && args.get("expectedRevision").is_none() {
            args["expectedRevision"] = json!(crate::window::ABSENT_REVISION);
        }
        Ok(Self { id, name, args })
    }
}

pub(super) fn run(
    request: &Request,
    mut scope: ToolScope,
    state: &Mutex<State>,
) -> Result<(String, Vec<Value>)> {
    let mut connector = None;
    let trusted = connector::trusted_workspace(&scope, &mut connector, state)?;
    let wire = request.wire;
    let mut body = wire.body(&request.model, &request.messages);
    let mut prefix = super::compact::Prefix::new(wire, &body);
    if trusted {
        super::instructions::include_workspace(
            &mut body,
            request,
            std::path::Path::new(&scope.cwd),
        )?;
    }
    prefix.with_guidance(wire, &body);
    let mut external = scope.catalog(trusted, state)?;
    register_tools(&scope, request, &external, &mut body, trusted);
    let mut used = BTreeSet::new();
    let mut exchange = Vec::new();
    for round in 0..MAX_MODEL_REQUESTS {
        let reply = transport::send_tool_step(request, &body, state)?;
        let Some(batch) = wire.batch(&reply, round)? else {
            let text = wire.decode(&reply)?;
            return Ok((redact(&text, request.secret.as_deref()), exchange));
        };
        ensure!(
            round + 1 < MAX_MODEL_REQUESTS,
            "The turn reached its model request limit"
        );
        let secret = request.secret.as_deref();
        ensure!(
            !contains_secret(&batch.assistant, secret),
            "Provider tool message contained a credential"
        );
        let catalog_revision = external.workspace_connections();
        let prepared = prepare_calls(&batch.calls, secret, &mut used)?;
        let commentary = wire.public_text(&reply);
        if !commentary.is_empty() {
            (scope.update)(
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":commentary}}),
            )?;
        }
        let mut results = Vec::new();
        let mut remaining = MAX_CONTEXT_BYTES
            .saturating_sub(body.to_string().len() + batch.assistant.to_string().len());
        for (call, raw) in prepared.into_iter().zip(batch.calls.iter()) {
            ensure!(
                remaining > 0,
                "Tool conversation exceeds context byte limit"
            );
            let result = execute(
                &mut scope,
                &mut connector,
                &mut external,
                &call,
                state,
                request,
            )
            .unwrap_or_else(|error| {
                safe_tool_output(
                    tools::error_result(&redact(&error.to_string(), secret)),
                    secret,
                )
            });
            if call.name == "compact" && result["compacted"] == true {
                prefix.apply(
                    wire,
                    &mut body,
                    call.args["summary"]
                        .as_str()
                        .expect("validated summary")
                        .trim(),
                );
            }
            remaining = remaining
                .checked_sub(result.to_string().len())
                .context("Tool conversation exceeds context byte limit")?;
            results.push((raw.clone(), result));
        }
        if catalog_revision != external.workspace_connections() {
            register_tools(&scope, request, &external, &mut body, trusted);
        }
        let feedback = wire.results(&batch.assistant, &results);
        let rows = body[wire.rows_key()]
            .as_array_mut()
            .expect("provider messages array");
        rows.push(batch.assistant.clone());
        rows.extend(feedback.iter().cloned());
        let history = if display::omit_skill_bodies(&external, &mut results) {
            wire.results(&batch.assistant, &results)
        } else {
            feedback
        };
        exchange.push(batch.assistant);
        exchange.extend(history);
    }
    bail!("The turn reached its model request limit")
}

fn register_tools(
    scope: &ToolScope,
    request: &Request,
    catalog: &Catalog,
    body: &mut Value,
    trusted: bool,
) {
    let mut tools = definitions(scope.socket.is_some(), scope.can_bash);
    if request.messages.len() > 1 {
        tools.push(super::compact::definition());
    }
    if trusted {
        tools.extend(extensions::definitions(scope, request));
    }
    tools.extend(catalog.definitions());
    request.wire.register(body, tools);
}

fn prepare_calls<'a>(
    calls: &'a [Value],
    secret: Option<&str>,
    used: &mut BTreeSet<String>,
) -> Result<Vec<ToolCall<'a>>> {
    let mut prepared = Vec::new();
    for call in calls {
        let parsed = ToolCall::parse(call)?;
        ensure!(
            parsed.args.is_object(),
            "Function arguments must be an object"
        );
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
    Ok(prepared)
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
    let mut definitions = tools::TOOLS
        .iter()
        .filter(|_| workspace)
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
    request: &Request,
) -> Result<Value> {
    ensure_active(state)?;
    let remote = external.target(call.name, &call.args);
    let (target, is_mutation) = if call.name == "compact" {
        ensure!(
            request.messages.len() > 1,
            "No earlier conversation to compact"
        );
        tools::validate(
            &super::compact::definition()["function"]["parameters"],
            &call.args,
            "arguments",
        )
        .map_err(anyhow::Error::msg)?;
        (String::new(), false)
    } else if let Some(title) = &remote {
        (title.clone(), true)
    } else if extensions::supported(call.name) && scope.socket.is_some() {
        extensions::preview(call, scope, request)?
    } else if call.name == "bash" && scope.can_bash {
        let command = bash_command(&call.args)?;
        (
            format!("/bin/bash -c {} in {}", json!(command), scope.cwd),
            true,
        )
    } else {
        ensure!(scope.socket.is_some(), "Tool is unavailable in this turn");
        let spec = tools::find(call.name).context("Tool is unavailable in this turn")?;
        tools::validate(&(spec.schema)(), &call.args, "arguments").map_err(anyhow::Error::msg)?;
        if call.name == "edit" {
            ensure!(
                call.args["expectedRevision"].is_string(),
                "Read this file and pass its expectedRevision before editing"
            );
        }
        let target = if spec.read_only {
            call.args["path"].as_str().unwrap_or("").to_owned()
        } else {
            call.args.to_string()
        };
        (target, !spec.read_only)
    };
    let title = format!("{} {target}", call.name);
    let update = |status| display::tool(call, status);
    (scope.update)(update("pending"))?;
    let result = (|| {
        if is_mutation {
            approve(scope, call.id, &title, state)?;
        }
        ensure_active(state)?;
        (scope.update)(update("in_progress"))?;
        super::binding::authorize(state)?;
        let result = if call.name == "compact" {
            (scope.host_request)(super::compact::METHOD, call.args.clone(), state)
        } else if external.is_workspace_call(call.name) {
            ensure!(
                connector::trusted_workspace(scope, connector, state)?,
                "A matching trusted workspace is required"
            );
            external.workspace_call(
                call.name,
                &call.args,
                std::path::Path::new(&scope.cwd),
                state,
            )
        } else if remote.is_some() {
            external.call(call.name, &call.args, state)
        } else if extensions::supported(call.name) {
            extensions::run(scope, connector, call, state, request)
        } else if call.name == "bash" {
            bash(scope, &call.args, state)
        } else {
            connector_call(scope, connector, call, state)
        }?;
        Ok(result)
    })();
    let result = result.map(|value| safe_tool_output(value, request.secret.as_deref()));
    let visible =
        !external.is_skill(call.name) && !matches!(call.name, "activate_skill" | "read_skill_file");
    (scope.update)(display::finished(
        call,
        &result,
        visible,
        request.secret.as_deref(),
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

pub(super) fn ensure_active(state: &Mutex<State>) -> Result<()> {
    ensure!(
        !state.lock().expect("turn state mutex").cancelled,
        "Turn cancelled"
    );
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
