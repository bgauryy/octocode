//! Provenance and permission-scope metadata for external MCP, skill, and editor plugin tools.

use serde_json::Value;

use super::Catalog;
use crate::direct::envelope::ToolOrigin;
use crate::direct::permissions::PermissionScope;

impl Catalog {
    /// Whether repeating a read-only external/plugin tool with identical args is idempotent.
    pub(in crate::agent) fn is_idempotent_read(&self, name: &str) -> bool {
        self.tools
            .get(name)
            .is_some_and(|t| t.read_only && t.idempotent)
    }

    /// Origin metadata used to stamp the trust envelope on a completed tool output.
    pub(in crate::agent) fn tool_origin<'a>(&'a self, name: &str) -> ToolOrigin<'a> {
        if self.is_skill(name) {
            return ToolOrigin::Skill;
        }
        if self.editor_name(name).is_some() {
            return ToolOrigin::Plugin;
        }
        if let Some(tool) = self.tools.get(name).filter(|t| t.peer.is_some()) {
            return ToolOrigin::ExternalMcp {
                server: &tool.server,
                tool: &tool.name,
            };
        }
        ToolOrigin::Core
    }

    /// Maps an external MCP, remote skill, workspace MCP, or editor plugin call to its [`PermissionScope`].
    pub(in crate::agent) fn permission_scope(
        &self,
        cwd: &str,
        name: &str,
        args: &Value,
    ) -> Option<PermissionScope> {
        if name == super::workspace::CONNECT {
            let server = args["server"].as_str()?;
            let spec = self.workspace.available.get(server)?;
            return Some(PermissionScope::McpConnect {
                cwd: cwd.to_owned(),
                server: server.to_owned(),
                revision: spec.revision.clone(),
            });
        }
        if let Some((server, op)) = self.skills.route_info(name) {
            let uri = args["uri"]
                .as_str()
                .or_else(|| args["cursor"].as_str())
                .unwrap_or("*");
            let revision = args["revision"].as_str().unwrap_or("manifest");
            let binding = self.receipts.revision(name)?;
            return Some(PermissionScope::Skill {
                cwd: cwd.to_owned(),
                target: format!("{server}:{op}:{uri}"),
                revision: format!("{binding}:{revision}"),
            });
        }
        if let Some(tool) = self.tools.get(name) {
            if tool.peer.is_none() {
                return Some(PermissionScope::PluginTool {
                    cwd: cwd.to_owned(),
                    name: tool.name.clone(),
                    read_only: tool.read_only,
                });
            }
            return Some(PermissionScope::McpTool {
                cwd: cwd.to_owned(),
                server: tool.server.clone(),
                tool: tool.name.clone(),
                revision: self.receipts.revision(name)?.to_owned(),
            });
        }
        None
    }
}
