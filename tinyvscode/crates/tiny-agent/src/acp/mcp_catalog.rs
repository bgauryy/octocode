//! MCP registrations shared by native ACP, Codex and supported Terminal launches.
use std::path::Path;

use serde_json::{Value, json};

use super::ExternalMcpServer;

pub(crate) const EDITOR: &str = "tinyeditor";
const SKILLS: &str = "tinyeditor-skills";

pub fn reserved_editor_server(name: &str) -> bool {
    matches!(name, EDITOR | SKILLS)
}

/// Configurations for the local editor and, when connected, its scoped skills server.
pub fn editor_servers(proxy_exe: &Path, socket: Option<&Path>) -> Vec<ExternalMcpServer> {
    let connector = |name: &str, arg: &str| ExternalMcpServer {
        name: name.to_owned(),
        command: proxy_exe.to_string_lossy().into_owned(),
        args: vec![arg.to_owned()],
        env: socket
            .map(|socket| {
                (
                    crate::socket::SOCKET_ENV.into(),
                    socket.to_string_lossy().into_owned(),
                )
            })
            .into_iter()
            .collect(),
    };
    let mut result = vec![connector(EDITOR, "--mcp")];
    if socket.is_some() {
        result.push(connector(SKILLS, "--workspace-skills"));
    }
    result
}

pub(crate) fn build_mcp_servers(
    proxy_exe: Option<&Path>,
    socket: Option<&Path>,
    external: &[ExternalMcpServer],
) -> Value {
    let editor = proxy_exe.map_or_else(Vec::new, |path| editor_servers(path, socket));
    let other = external.iter().filter(|server| {
        !server.name.trim().is_empty()
            && !reserved_editor_server(server.name.trim())
            && !server.command.trim().is_empty()
    });
    Value::Array(editor.iter().chain(other).map(|server| json!({
        "name": server.name.trim(),
        "command": server.command,
        "args": server.args,
        "env": server.env.iter().map(|(name, value)| json!({"name":name,"value":value})).collect::<Vec<_>>(),
    })).collect())
}
