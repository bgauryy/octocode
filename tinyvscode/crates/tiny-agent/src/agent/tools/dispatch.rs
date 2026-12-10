use super::{
    Catalog, Request, State, ToolCall, ToolScope, bash, bash_action, connector, connector_call,
    display, ensure_active, extensions, safe_tool_output, validate_bash_args,
};
use crate::direct::external::{
    receipts::{RECEIPT, now_unix_secs, record_hot_use},
    workspace::CONNECT,
};
use crate::direct::permissions::{self, PermissionScope};
use crate::{LocalStream, tools};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{io::BufReader, sync::Mutex};

pub(super) fn execute(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
    request: &Request,
) -> Result<Value> {
    let unstated = super::intent::Intent::default();
    execute_stated(
        scope,
        connector,
        external,
        (call, &unstated),
        state,
        request,
    )
}

/// [`execute`] for a call the model made with a goal and a reason (see [`super::intent`]).
pub(super) fn execute_stated(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    (call, intent): (&ToolCall<'_>, &super::intent::Intent),
    state: &Mutex<State>,
    request: &Request,
) -> Result<Value> {
    ensure_active(state)?;
    // `plan` updates the live `Tasks` checklist directly via `_tinyeditor/session/plan` without a tool card.
    if call.name == super::plan_tool::NAME {
        return super::plan_tool::execute(scope, &call.args, request.secret.as_deref(), state)
            .map(|value| safe_tool_output(value, request.secret.as_deref()));
    }
    let mcp_name = if call.name == "mcp" && call.args["type"] == "call" {
        external.resolve_mcp(&call.args).ok().map(str::to_owned)
    } else {
        None
    };
    let name = mcp_name.as_deref().unwrap_or(call.name);
    let public_label = external.public_label(name);
    let label = |mut update: Value| {
        if let Some(title) = &public_label {
            update["title"] = json!(title);
        }
        update
    };
    let update = |status: &str| intent.decorate(label(display::tool(call, status)));
    (scope.update)(update("pending"))?;
    let result = if call.name == crate::direct::ask::NAME {
        crate::direct::ask::execute(scope, call.id, &call.args, request.secret.as_deref(), state)
    } else if call.name == super::a2a_tool::NAME {
        (scope.update)(update("in_progress"))?;
        super::a2a_tool::execute(scope, connector, &call.args, request, state)
    } else if call.name == super::swarm_tool::NAME {
        (scope.update)(update("in_progress"))?;
        super::swarm_tool::execute(scope, connector, call.id, &call.args, request, state)
    } else {
        run_governed(
            scope,
            connector,
            external,
            (call, intent),
            state,
            request.secret.as_deref(),
            &update,
        )
    };
    let result = result.map(|value| safe_tool_output(value, request.secret.as_deref()));
    let visible =
        !external.is_skill(name) && !matches!(call.name, "activate_skill" | "read_skill_file");
    let mut update = display::finished(call, &result, visible, request.secret.as_deref());
    let key = request.secret.as_deref();
    display::observe(call, &result, &scope.cwd, key, state, &mut update);
    if update["status"] == "completed" {
        if let Some(rev) = external.tool_revision(name) {
            record_hot_use(&scope.cwd, rev, now_unix_secs());
        }
        if let Some(receipt) = external.receipt(name) {
            update["_meta"][RECEIPT] = receipt;
        }
    }
    (scope.update)(intent.decorate(label(update)))?;
    result
}

fn run_governed(
    scope: &mut ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    (call, intent): (&ToolCall<'_>, &super::intent::Intent),
    state: &Mutex<State>,
    secret: Option<&str>,
    update: &dyn Fn(&str) -> Value,
) -> Result<Value> {
    let (target, perm_scope) = if call.name == "mcp" {
        mcp_proposal(call, external, scope)?
    } else {
        proposal(call, scope, state)?
    };
    let (_, action) = display::presentation(call);
    let title = intent.consent(format!("{action} · {target}"));
    permissions::authorize_call(
        &scope.permissions,
        &mut scope.host_request,
        call.id,
        &title,
        &perm_scope,
        state,
    )?;
    ensure_active(state)?;
    (scope.update)(update("in_progress"))?;
    crate::direct::binding::authorize(state)?;
    if call.name == "mcp" {
        mcp_run(scope, connector, external, call, state)
    } else if call.name == "codemod" {
        super::codemod::execute(scope, connector, call, state)
    } else if call.name == super::memory_tool::NAME {
        super::memory_tool::execute(scope, connector, &call.args, secret, state)
    } else if call.name == "compact" {
        (scope.host_request)(crate::direct::compact::METHOD, call.args.clone(), state)
    } else if extensions::supported(call.name) {
        extensions::run(scope, connector, call, state)
    } else if call.name == "bash" {
        bash(scope, &call.args, state)
    } else {
        connector_call(scope, connector, call, state)
    }
}

fn proposal(
    call: &ToolCall<'_>,
    scope: &ToolScope,
    state: &Mutex<State>,
) -> Result<(String, PermissionScope)> {
    Ok(if call.name == "codemod" {
        let definition = super::codemod::definition();
        tools::validate(
            &definition["function"]["parameters"],
            &call.args,
            "arguments",
        )
        .map_err(anyhow::Error::msg)?;
        let runtime = call.args["runtime"]
            .as_str()
            .context("Missing codemod runtime")?;
        (
            format!("{runtime} in {}\nArguments: {}", scope.cwd, call.args),
            PermissionScope::Codemod {
                cwd: scope.cwd.clone(),
                runtime: runtime.to_owned(),
            },
        )
    } else if call.name == super::memory_tool::NAME {
        super::memory_tool::validate_args(&call.args)?;
        if super::memory_tool::is_read_only(&call.args) {
            (
                call.args["query"].as_str().unwrap_or("list").to_owned(),
                PermissionScope::SafeRead,
            )
        } else {
            let id = call.args["id"].as_str().unwrap_or_default();
            (
                format!("{} `{id}` in {}", call.args["action"], scope.cwd),
                PermissionScope::WorkspaceUi {
                    cwd: scope.cwd.clone(),
                    tool: super::memory_tool::NAME.to_owned(),
                },
            )
        }
    } else if call.name == "compact" {
        tools::validate(
            &crate::direct::compact::definition()["function"]["parameters"],
            &call.args,
            "arguments",
        )
        .map_err(anyhow::Error::msg)?;
        (String::new(), PermissionScope::SafeRead)
    } else if extensions::supported(call.name) && scope.socket.is_some() {
        extensions::preview(call, scope)?
    } else if call.name == "bash" && scope.can_bash {
        bash_proposal(call, scope, state)?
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
        let path = call.args["path"].as_str().unwrap_or("");
        if call.name == "debug"
            && !matches!(
                call.args["action"].as_str(),
                Some("status" | "output" | "stack" | "scopes")
            )
        {
            (
                call.args.to_string(),
                PermissionScope::Bash {
                    cwd: scope.cwd.clone(),
                    command: format!("debug {}", call.args),
                },
            )
        } else if spec.read_only
            || (call.name == "debug"
                && matches!(
                    call.args["action"].as_str(),
                    Some("status" | "output" | "stack" | "scopes")
                ))
        {
            (path.to_owned(), PermissionScope::SafeRead)
        } else if matches!(call.name, "edit" | "write") {
            (
                call.args.to_string(),
                PermissionScope::workspace_edit(&scope.cwd, path),
            )
        } else {
            (
                call.args.to_string(),
                PermissionScope::WorkspaceUi {
                    cwd: scope.cwd.clone(),
                    tool: call.name.to_owned(),
                },
            )
        }
    })
}

fn bash_proposal(
    call: &ToolCall<'_>,
    scope: &ToolScope,
    state: &Mutex<State>,
) -> Result<(String, PermissionScope)> {
    let cmd_opt = validate_bash_args(&call.args, state)?;
    match bash_action(&call.args) {
        "poll" | "kill" => {
            ensure!(
                !scope
                    .permissions
                    .lock()
                    .expect("session permissions mutex")
                    .is_read_only(),
                "Blocked by read-only permission mode: The user denied this tool call"
            );
            let tid = call.args["terminalId"].as_str().unwrap_or_default();
            Ok((tid.to_owned(), PermissionScope::SafeRead))
        }
        _ => {
            let command = cmd_opt.unwrap_or_default();
            let (shell, flag) = super::resolve_shell_runner().unwrap_or(("/bin/sh", "-c"));
            Ok((
                format!("{shell} {flag} {} in {}", json!(command), scope.cwd),
                PermissionScope::Bash {
                    cwd: scope.cwd.clone(),
                    command,
                },
            ))
        }
    }
}

fn mcp_proposal(
    call: &ToolCall<'_>,
    external: &Catalog,
    scope: &ToolScope,
) -> Result<(String, PermissionScope)> {
    if call.args["type"] == "list" {
        return external.mcp_connect_args(&call.args).map_or_else(
            || {
                Ok((
                    call.args["server"]
                        .as_str()
                        .unwrap_or("list servers")
                        .to_owned(),
                    PermissionScope::SafeRead,
                ))
            },
            |connect| remote_proposal(external, scope, CONNECT, &connect),
        );
    }
    let name = external.resolve_mcp(&call.args)?;
    let args = mcp_arguments(&call.args);
    external.validate_mcp(name, &args)?;
    remote_proposal(external, scope, name, &args)
}

fn mcp_run(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    call: &ToolCall<'_>,
    state: &Mutex<State>,
) -> Result<Value> {
    if call.args["type"] == "list" {
        if external.needs_workspace_connection(&call.args) {
            require_trusted(scope, connector, state)?;
            return external.mcp_connect_and_list(
                &call.args,
                std::path::Path::new(&scope.cwd),
                state,
            );
        }
        return external.list_mcp(&call.args);
    }
    let name = external.resolve_mcp(&call.args)?.to_owned();
    let args = mcp_arguments(&call.args);
    remote_run(scope, connector, external, call.id, &name, &args, state)
}

fn mcp_arguments(args: &Value) -> Value {
    args.get("arguments").cloned().unwrap_or_else(|| json!({}))
}

fn remote_proposal(
    external: &Catalog,
    scope: &ToolScope,
    name: &str,
    args: &Value,
) -> Result<(String, PermissionScope)> {
    let title = external
        .target(name, args)
        .context("Unknown MCP tool target")?;
    let permission = external
        .permission_scope(&scope.cwd, name, args)
        .context("Unknown external tool permission scope")?;
    Ok((title, permission))
}

fn require_trusted(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    state: &Mutex<State>,
) -> Result<()> {
    ensure!(
        connector::trusted_workspace(scope, connector, state)?,
        "A matching trusted workspace is required"
    );
    Ok(())
}

fn remote_run(
    scope: &ToolScope,
    connector: &mut Option<BufReader<LocalStream>>,
    external: &mut Catalog,
    id: &str,
    name: &str,
    args: &Value,
    state: &Mutex<State>,
) -> Result<Value> {
    if external.is_workspace_call(name) {
        require_trusted(scope, connector, state)?;
        external.workspace_call(name, args, std::path::Path::new(&scope.cwd), state)
    } else if let Some(name) = external.editor_name(name) {
        require_trusted(scope, connector, state)?;
        connector_call(
            scope,
            connector,
            &ToolCall {
                id,
                name,
                args: args.clone(),
            },
            state,
        )
    } else {
        external.invoke(name, args, state)
    }
}
