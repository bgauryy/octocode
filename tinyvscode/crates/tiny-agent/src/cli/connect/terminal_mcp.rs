//! Per-launch MCP configuration for vendor CLIs with a native override flag.
use std::path::Path;

use anyhow::Result;
use serde_json::{Map, json};

use crate::acp::{ExternalMcpServer, editor_servers};

#[derive(Clone, Copy)]
pub(crate) enum Vendor {
    Claude,
    Codex,
}

impl Vendor {
    pub(crate) fn detect(program: &str, args: &[String]) -> Option<Self> {
        if args.iter().any(|arg| arg == "--") {
            return None;
        }
        match Path::new(program).file_stem()?.to_str()? {
            "codex" => Some(Self::Codex),
            "claude"
                if !args.iter().any(|arg| {
                    matches!(arg.as_str(), "--mcp-config" | "--strict-mcp-config")
                        || arg.starts_with("--mcp-config=")
                }) =>
            {
                Some(Self::Claude)
            }
            _ => None,
        }
    }

    pub(crate) fn launch_args(
        self,
        user_args: &[String],
        launcher: &Path,
        socket: &Path,
        external: &[ExternalMcpServer],
    ) -> Result<Vec<String>> {
        let mut servers = Map::new();
        let editor = editor_servers(launcher, Some(socket));
        for server in external.iter().chain(&editor) {
            // Codex treats dots as nested config keys. Profile IDs use the same safe alphabet.
            if !server.name.is_empty()
                && server
                    .name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                servers.insert(
                    server.name.clone(),
                    json!({
                        "command": server.command,
                        "args": server.args,
                        "env": server.env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
                    }),
                );
            }
        }
        let args = match self {
            Self::Claude => user_args
                .iter()
                .cloned()
                .chain([
                    "--mcp-config".to_owned(),
                    json!({"mcpServers": servers}).to_string(),
                ])
                .collect(),
            Self::Codex => {
                let mut args = Vec::new();
                for (name, server) in servers {
                    let config = toml::Value::try_from(server)?;
                    args.extend(["-c".to_owned(), format!("mcp_servers.{name}={config}")]);
                }
                args.extend_from_slice(user_args);
                args
            }
        };
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn session_mcp_overlay_serializes_endpoints_without_a_prompt() {
        let launcher = Path::new("/fixture path/tinyeditor");
        let socket = Path::new("/fixture path/agent.sock");
        let external = [ExternalMcpServer {
            name: "docs".into(),
            command: launcher.to_string_lossy().into_owned(),
            args: vec!["--mcp-server".into(), "docs".into()],
            env: vec![],
        }];
        let claude = Vendor::Claude
            .launch_args(&[], launcher, socket, &external)
            .unwrap();
        assert_eq!(claude[0], "--mcp-config");
        let data: Value = serde_json::from_str(&claude[1]).unwrap();
        assert_eq!(data["mcpServers"]["tinyeditor"]["args"], json!(["--mcp"]));
        assert_eq!(
            data["mcpServers"]["tinyeditor"]["env"]["TINYEDITOR_SOCKET"],
            json!(socket)
        );
        assert_eq!(
            data["mcpServers"]["docs"]["args"],
            json!(["--mcp-server", "docs"])
        );
        assert_eq!(
            data["mcpServers"]["tinyeditor-skills"]["args"],
            json!(["--workspace-skills"])
        );
        assert_eq!(claude.len(), 2);

        let codex = Vendor::Codex
            .launch_args(&[], launcher, socket, &external)
            .unwrap();
        assert_eq!(codex.len(), 6);
        for pair in codex.chunks_exact(2) {
            assert_eq!(pair[0], "-c");
            let parsed: toml::Value = toml::from_str(&pair[1]).unwrap();
            let name = pair[1]
                .split_once('=')
                .unwrap()
                .0
                .strip_prefix("mcp_servers.")
                .unwrap();
            assert_eq!(
                parsed["mcp_servers"][name]["command"].as_str(),
                launcher.to_str()
            );
            assert!(parsed["mcp_servers"][name]["args"].is_array());
        }
    }

    #[test]
    fn explicit_claude_mcp_and_unsupported_cli_configurations_are_preserved() {
        assert!(Vendor::detect("/fixture/claude", &["--strict-mcp-config".into()]).is_none());
        assert!(Vendor::detect("/fixture/claude", &["--mcp-config=fixture.json".into()]).is_none());
        assert!(Vendor::detect("agy", &[]).is_none());
        assert!(Vendor::detect("codex", &["--".into()]).is_none());
    }
}
