//! Explicit skill loading and isolated single-request delegation.
use super::{
    BTreeSet, BufReader, Context, LocalStream, Mutex, Request, Result, State, ToolCall, ToolScope,
    Value, bail, ensure, ensure_active, json, transport,
};
use std::path::Path;
mod skills;

const NAMES: [&str; 4] = [
    "list_skills",
    "activate_skill",
    "read_skill_file",
    "delegate",
];

fn definition(name: &str, scope: &ToolScope, request: &Request) -> Value {
    let (description, properties, required) = match name {
        "list_skills" => (
            "List available skill IDs and descriptions. Use next_offset for subsequent pages.",
            json!({"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":100}}),
            json!([]),
        ),
        "read_skill_file" => (
            "Read a file referenced by a skill after user approval. Use the qualified skill ID and bundle-relative path. Text is UTF-8; binary pages are base64. Offset and limit count bytes.",
            json!({"id":{"type":"string"},"path":{"type":"string"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":65536}}),
            json!(["id", "path"]),
        ),
        "activate_skill" => (
            "Load a listed skill's instructions after approval.",
            json!({"id":{"type":"string"}}),
            json!(["id"]),
        ),
        _ => {
            let mut models = BTreeSet::from([request.model.as_str()]);
            if let Some(profile) = &scope.harness {
                models.extend(profile.models.iter().map(String::as_str));
            }
            (
                "Ask a child model on this profile a single question. Include relevant workspace guidance in the approved context. Only task and context are sent. The child has no tools or conversation history. Each request needs approval.",
                json!({"task":{"type":"string"},"context":{"type":"string"},"model":{"type":"string","description":"Optional configured model ID; defaults to current model","enum":models}}),
                json!(["task", "context"]),
            )
        }
    };
    json!({"type":"function","function":{"name":name,"description":description,"parameters":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}})
}

pub(super) fn definitions(scope: &ToolScope, request: &Request) -> Vec<Value> {
    NAMES
        .iter()
        .map(|name| definition(name, scope, request))
        .collect()
}

pub(super) fn supported(name: &str) -> bool {
    NAMES.contains(&name)
}

fn field<'a>(call: &'a ToolCall<'_>, name: &str) -> Result<&'a str> {
    call.args[name].as_str().context("Missing text argument")
}

fn model<'a>(call: &'a ToolCall<'_>, scope: &ToolScope, request: &'a Request) -> Result<&'a str> {
    let model = match call.args.get("model") {
        Some(value) => value.as_str().context("Invalid model ID")?,
        None => &request.model,
    };
    ensure!(
        model == request.model
            || scope
                .harness
                .as_ref()
                .is_some_and(|config| config.models.iter().any(|id| id == model)),
        "Model is outside this profile"
    );
    Ok(model)
}

pub(super) fn preview(
    call: &ToolCall<'_>,
    scope: &ToolScope,
    request: &Request,
) -> Result<(String, bool)> {
    let schema = definition(call.name, scope, request);
    crate::tools::validate(&schema["function"]["parameters"], &call.args, "arguments")
        .map_err(anyhow::Error::msg)?;
    match call.name {
        "list_skills" => Ok(("available instructions".into(), false)),
        "read_skill_file" => Ok((
            format!("{} / {}", field(call, "id")?, field(call, "path")?),
            true,
        )),
        "activate_skill" => Ok((field(call, "id")?.to_owned(), true)),
        "delegate" => {
            let model = model(call, scope, request)?;
            let task = field(call, "task")?;
            ensure!(!task.trim().is_empty(), "A delegated task is required");
            Ok((
                format!(
                    "to {model}\nTask: {task}\nContext: {}",
                    field(call, "context")?
                ),
                true,
            ))
        }
        _ => bail!("Unknown tool"),
    }
}

pub(super) fn run(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
    parent: &Request,
) -> Result<Value> {
    ensure!(
        super::connector::trusted_workspace(scope, connector, state)?,
        "A matching trusted workspace is required"
    );
    ensure_active(state)?;
    let result = match call.name {
        "delegate" => {
            let model = model(call, scope, parent)?.to_owned();
            let child = Request {
                wire: parent.wire,
                base_url: parent.base_url.clone(),
                model: model.clone(),
                secret: parent.secret.clone(),
                messages: vec![crate::direct::Message::User(
                    json!({"task":field(call,"task")?,"context":field(call,"context")?})
                        .to_string(),
                )],
            };
            let reply = transport::send_with_instructions(
                &child,
                state,
                crate::direct::instructions::CHILD,
            )?;
            json!({"model":model,"result":reply})
        }
        _ => skills::lookup(
            Path::new(&scope.cwd),
            &scope
                .harness
                .as_ref()
                .context("Missing skills configuration")?
                .personal_home,
            call.args.get("id").and_then(Value::as_str),
            call.name != "list_skills",
            &call.args,
        )?,
    };
    Ok(json!({"content":[{"type":"text","text":result.to_string()}]}))
}
