//! Explicit, exact-argument extensions to a research worker's default read capabilities.
//! Discovery hints alone never grant authority: parent policy and pinned revision must agree.
use super::{Catalog, ToolCall, ToolScope, extensions, facade};
use crate::direct::permissions::{PermissionScope, PolicyVerdict, SessionPermissions};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    pub tool: String,
    pub arguments: Value,
    pub revision: String,
    #[serde(default, rename = "serverRevision")]
    pub server_revision: Option<String>,
}

pub(super) fn schema() -> Value {
    json!({"type":"array","items":{"type":"object","required":["tool","arguments","revision"],"additionalProperties":false,"properties":{
        "tool":{"type":"string","enum":["mcp","skill"]},"arguments":{"type":"object"},"revision":{"type":"string","minLength":1},"serverRevision":{"type":"string","minLength":1}
    }}})
}

pub(super) fn connect(
    grants: &[Grant],
    scope: &ToolScope,
    catalog: &mut Catalog,
    parent: &SessionPermissions,
    state: &std::sync::Mutex<super::State>,
) -> Result<()> {
    for grant in grants.iter().filter(|grant| grant.tool == "mcp") {
        if let Some(args) = catalog.mcp_connect_args(&grant.arguments) {
            ensure!(grant.arguments["type"] == "call", "Grant an exact MCP call");
            let revision = catalog
                .workspace_revision(&grant.arguments)
                .context("Missing workspace revision")?;
            ensure!(
                grant.server_revision.as_deref() == Some(revision),
                "Workspace MCP configuration revision changed; refresh the grant"
            );
            let policy = PermissionScope::McpConnect {
                cwd: scope.cwd.clone(),
                server: args["server"].as_str().context("Missing server")?.into(),
                revision: revision.into(),
            };
            ensure!(
                matches!(parent.evaluate_in(&policy, true), PolicyVerdict::Allow),
                "Parent policy does not allow connecting worker MCP server"
            );
            catalog.mcp_connect_and_list(
                &grant.arguments,
                std::path::Path::new(&scope.cwd),
                state,
            )?;
        }
    }
    validate(grants, scope, catalog, parent)
}

fn permission(grant: &Grant, scope: &ToolScope, catalog: &Catalog) -> Result<PermissionScope> {
    let raw = ToolCall {
        id: "worker-grant",
        name: &grant.tool,
        args: grant.arguments.clone(),
    };
    let call = facade::route(&raw, scope, true)?;
    let permission = if call.name == "mcp" {
        ensure!(
            call.args["type"] == "call",
            "Workers cannot connect or install MCP servers"
        );
        let name = catalog.resolve_mcp(&call.args)?;
        ensure!(
            catalog.is_idempotent_read(name),
            "Worker MCP grants require declared read-only idempotent effects plus parent policy"
        );
        ensure!(
            catalog.tool_revision(name) == Some(grant.revision.as_str()),
            "Worker MCP schema revision changed; refresh the grant"
        );
        catalog.validate_mcp(name, &call.args["arguments"])?;
        catalog
            .permission_scope(&scope.cwd, name, &call.args["arguments"])
            .context("Missing MCP policy")?
    } else {
        ensure!(
            matches!(call.name, "activate_skill" | "read_skill_file"),
            "Grant one selected skill resource, not discovery of arbitrary skills"
        );
        let (_, policy) = extensions::preview(&call, scope)?;
        let PermissionScope::Skill { revision, .. } = &policy else {
            anyhow::bail!("Expected a pinned skill resource");
        };
        ensure!(
            *revision == grant.revision,
            "Worker skill revision changed; refresh the grant"
        );
        policy
    };
    Ok(permission)
}

pub(super) fn validate(
    grants: &[Grant],
    scope: &ToolScope,
    catalog: &Catalog,
    parent: &SessionPermissions,
) -> Result<()> {
    for grant in grants {
        let policy = permission(grant, scope, catalog)?;
        ensure!(
            matches!(parent.evaluate_in(&policy, true), PolicyVerdict::Allow),
            "Parent policy does not allow worker grant"
        );
    }
    Ok(())
}

pub(super) fn definitions(grants: &[Grant], scope: &ToolScope, catalog: &Catalog) -> Vec<Value> {
    facade::definitions(scope, true, catalog)
        .into_iter()
        .filter_map(|mut definition| {
            let name = definition["function"]["name"].as_str()?;
            let allowed: Vec<_> = grants
                .iter()
                .filter(|grant| grant.tool == name)
                .map(|grant| {
                    let mut args = grant.arguments.clone();
                    args["goal"] = json!("Read approved worker resource");
                    args
                })
                .collect();
            if allowed.is_empty() {
                return None;
            }
            // The full arguments object is an enum: no cross-product of independently allowed fields.
            definition["function"]["parameters"]["enum"] = json!(allowed);
            Some(definition)
        })
        .collect()
}

pub(super) fn check<'a>(
    grants: &'a [Grant],
    call: &ToolCall<'_>,
    scope: &ToolScope,
    catalog: &Catalog,
) -> Result<&'a Grant> {
    let args = super::intent::without(call).args;
    let grant = grants
        .iter()
        .find(|grant| grant.tool == call.name && grant.arguments == args)
        .context("Call is outside the exact worker grant")?;
    permission(grant, scope, catalog)?;
    Ok(grant)
}

pub(super) fn execute(
    grants: &[Grant],
    parent: &std::sync::Mutex<SessionPermissions>,
    scope: &mut ToolScope,
    (connection, catalog): (
        &mut Option<std::io::BufReader<crate::LocalStream>>,
        &mut Catalog,
    ),
    call: &ToolCall<'_>,
    request: &super::Request,
    state: &std::sync::Mutex<super::State>,
) -> Result<Value> {
    check(grants, call, scope, catalog)?;
    validate(
        grants,
        scope,
        catalog,
        &parent.lock().expect("parent permissions"),
    )?;
    // The exact approved resource runs through normal governance and hooks. General worker
    // authority stays read-only before and after this one call.
    let routed = facade::route(call, scope, true)?;
    let previous = std::mem::replace(
        &mut scope.permissions,
        std::sync::Arc::new(std::sync::Mutex::new(SessionPermissions::default())),
    );
    let result = super::dispatch::execute(scope, connection, catalog, &routed, state, request);
    scope.permissions = previous;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grants_are_exact_revision_bound_and_validate_discovery() {
        let scope = ToolScope {
            client_name: "fixture".into(),
            selected_skill: None,
            harness: None,
            cwd: "/fixture".into(),
            socket: Some("fixture".into()),
            external: vec![],
            hot_mcp: std::collections::BTreeMap::default(),
            can_bash: false,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(|_, _, _| anyhow::bail!("no effects")),
            update: Box::new(|_| Ok(())),
        };
        let mut catalog = Catalog::default();
        catalog.register_editor(&json!({"tools":[{"name":"plugin__fixture__read","description":"read fixture","annotations":{"readOnlyHint":true,"idempotentHint":true},"inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}}]})).unwrap();
        let args = json!({"type":"call","server":crate::acp::mcp_catalog::EDITOR,"tool":"plugin__fixture__read","arguments":{"path":"allowed.txt"}});
        let name = catalog.resolve_mcp(&args).unwrap();
        let grant = Grant {
            tool: "mcp".into(),
            arguments: args.clone(),
            revision: catalog.tool_revision(name).unwrap().into(),
            server_revision: None,
        };
        assert!(
            validate(
                std::slice::from_ref(&grant),
                &scope,
                &catalog,
                &SessionPermissions::default()
            )
            .is_ok()
        );
        let mut call = ToolCall {
            id: "test",
            name: "mcp",
            args,
        };
        assert!(check(std::slice::from_ref(&grant), &call, &scope, &catalog).is_ok());
        call.args["arguments"]["path"] = json!("different.txt");
        assert!(check(std::slice::from_ref(&grant), &call, &scope, &catalog).is_err());
        let mut stale = grant.clone();
        stale.revision = "old".into();
        assert!(validate(&[stale], &scope, &catalog, &SessionPermissions::default()).is_err());
        let definitions = definitions(&[grant], &scope, &catalog);
        let allowed = definitions[0]["function"]["parameters"]["enum"][0].clone();
        assert!(
            crate::tools::validate(&definitions[0]["function"]["parameters"], &allowed, "args")
                .is_ok()
        );
    }
    #[test]
    fn workspace_grants_check_configuration_and_parent_before_starting_server() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-worker-grants-tests");
        std::fs::create_dir_all(&base).unwrap();
        let root = tempfile::tempdir_in(base).unwrap();
        std::fs::write(
            root.path().join("mcp.json"),
            json!({"mcpServers":{"fixture":{"command":"nonexistent-worker-command"}}}).to_string(),
        )
        .unwrap();
        let mut scope = ToolScope {
            client_name: "fixture".into(),
            selected_skill: None,
            harness: None,
            cwd: root.path().to_string_lossy().into_owned(),
            socket: None,
            external: vec![],
            hot_mcp: std::collections::BTreeMap::default(),
            can_bash: false,
            permissions: std::sync::Arc::default(),
            host_request: Box::new(|_, _, _| anyhow::bail!("no effects")),
            update: Box::new(|_| Ok(())),
        };
        let mut catalog = Catalog::default();
        catalog
            .discover_workspace(root.path(), &mut scope.update)
            .unwrap();
        let arguments =
            json!({"type":"call","server":"workspace/fixture","tool":"read","arguments":{}});
        let mut grant = Grant {
            tool: "mcp".into(),
            server_revision: Some(catalog.workspace_revision(&arguments).unwrap().into()),
            arguments,
            revision: "schema".into(),
        };
        let state = std::sync::Mutex::default();
        let denied = connect(
            std::slice::from_ref(&grant),
            &scope,
            &mut catalog,
            &SessionPermissions::read_only(),
            &state,
        )
        .unwrap_err();
        assert!(denied.to_string().contains("Parent policy"));
        grant.server_revision = Some("stale".into());
        let changed = connect(
            &[grant],
            &scope,
            &mut catalog,
            &SessionPermissions::default(),
            &state,
        )
        .unwrap_err();
        assert!(
            changed
                .to_string()
                .contains("configuration revision changed")
        );
    }
}
