use super::{
    BufReader, Catalog, Context, LocalStream, Mutex, PermissionScope, Result, State, ToolCall,
    ToolScope, Value, connector, connector_call, ensure, json,
};
use crate::direct::external::workspace::CONNECT;

pub(super) fn proposal(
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

pub(super) fn run(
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
