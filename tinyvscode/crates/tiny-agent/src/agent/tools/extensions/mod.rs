//! Governed local skill loading.
use super::{
    BufReader, Context, LocalStream, Mutex, Result, State, ToolCall, ToolScope, Value, bail,
    ensure, ensure_active, json,
};
use std::path::Path;
mod skills;
pub(super) use skills::prompt_catalog;
pub(in crate::agent) use skills::selected_id;
pub use skills::{LocalSkill, local_skill_catalog, serve_workspace_skills};

const NAMES: [&str; 3] = ["list_skills", "activate_skill", "read_skill_file"];

pub(super) fn skill_definition(name: &str) -> Option<Value> {
    let (description, properties, required) = match name {
        "list_skills" => (
            "List skills; page `offset`=`next_offset`.",
            json!({"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":100}}),
            json!([]),
        ),
        "read_skill_file" => (
            "Read bundle `path` in skill `id` (byte `offset`/`limit`).",
            json!({"id":{"type":"string"},"path":{"type":"string"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":65536}}),
            json!(["id", "path"]),
        ),
        "activate_skill" => (
            "Load `SKILL.md` for skill `id`.",
            json!({"id":{"type":"string"}}),
            json!(["id"]),
        ),
        _ => return None,
    };
    Some(
        json!({"name":name,"description":description,"parameters":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}),
    )
}

pub(super) fn supported(name: &str) -> bool {
    NAMES.contains(&name)
}

fn field<'a>(call: &'a ToolCall<'_>, name: &str) -> Result<&'a str> {
    call.args[name].as_str().context("Missing text argument")
}

pub(super) fn preview(
    call: &ToolCall<'_>,
    scope: &ToolScope,
) -> Result<(String, crate::direct::permissions::PermissionScope)> {
    use crate::direct::permissions::PermissionScope;
    let schema = skill_definition(call.name).context("Unknown skill operation")?;
    crate::tools::validate(&schema["parameters"], &call.args, "arguments")
        .map_err(anyhow::Error::msg)?;
    let revision = |id: &str, resource_path: Option<&str>| -> Result<String> {
        let Some(harness) = &scope.harness else {
            return Ok("ephemeral".to_owned());
        };
        skills::skill_revision(
            Path::new(&scope.cwd),
            &harness.personal_home,
            id,
            resource_path,
        )
    };
    match call.name {
        "list_skills" => Ok(("available instructions".into(), PermissionScope::SafeRead)),
        "read_skill_file" => {
            let id = field(call, "id")?;
            let path = field(call, "path")?;
            Ok((
                format!("{id} / {path}"),
                PermissionScope::Skill {
                    cwd: scope.cwd.clone(),
                    target: format!("{id}/{path}"),
                    revision: revision(id, Some(path))?,
                },
            ))
        }
        "activate_skill" => {
            let id = field(call, "id")?;
            Ok((
                id.to_owned(),
                PermissionScope::Skill {
                    cwd: scope.cwd.clone(),
                    target: id.to_owned(),
                    revision: revision(id, None)?,
                },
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
) -> Result<Value> {
    ensure!(
        super::connector::trusted_workspace(scope, connector, state)?,
        "A matching trusted workspace is required"
    );
    ensure_active(state)?;
    let mut result = skills::lookup(
        Path::new(&scope.cwd),
        &scope
            .harness
            .as_ref()
            .context("Missing skills configuration")?
            .personal_home,
        call.args.get("id").and_then(Value::as_str),
        call.name != "list_skills",
        &call.args,
    )?;
    if call.name != "list_skills" {
        let (_, permission) = preview(call, scope)?;
        if let crate::direct::permissions::PermissionScope::Skill { revision, .. } = permission {
            result["revision"] = json!(revision);
        }
    }
    Ok(json!({"content":[{"type":"text","text":result.to_string()}]}))
}
