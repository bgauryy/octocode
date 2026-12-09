//! Agent launch specifications, configuration revision digests, and MCP relay environment helpers.

use std::path::Path;

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use tiny_config::{AgentKind, AgentProfile, McpServerSpec};

use crate::acp::{ExternalMcpServer, reserved_editor_server};

/// Process launch strategy for a configured agent profile.
#[derive(Debug, Clone)]
pub enum Launch {
    Terminal(String, Vec<String>),
    Structured {
        program: String,
        args: Option<Vec<String>>,
        pass_env: Vec<String>,
    },
}

/// Deterministic SHA-256 hex digest of a serializable configuration record.
/// Tokens in legacy MCP env maps are never embedded in argv, session database keys, or logs.
pub fn revision(spec: &impl serde::Serialize) -> String {
    let data = serde_json::to_vec(spec).expect("configuration records have string keys");
    hex::encode(Sha256::digest(data))
}

pub fn profile_environment(profile: &AgentProfile) -> Vec<String> {
    let mut names: Vec<_> = profile.api_key_env.iter().cloned().collect();
    if profile.kind == AgentKind::Api {
        names.push("PI_CODING_AGENT_DIR".to_owned());
    }
    names
}

pub fn named_launch(home: &Path, id: &str, profile: &AgentProfile) -> Result<Launch> {
    if matches!(profile.kind, AgentKind::Api | AgentKind::Codex) {
        return Ok(Launch::Structured {
            program: std::env::current_exe()?.to_string_lossy().into_owned(),
            args: Some(vec![
                "--agent-api".into(),
                id.into(),
                revision(profile),
                home.to_string_lossy().into_owned(),
            ]),
            pass_env: profile_environment(profile),
        });
    }
    let Some(program) = profile.program.clone() else {
        bail!("CLI profile requires an executable")
    };
    Ok(if profile.kind == AgentKind::Terminal {
        Launch::Terminal(
            std::env::current_exe()?.to_string_lossy().into_owned(),
            vec![
                "--agent-terminal".into(),
                id.into(),
                revision(profile),
                home.to_string_lossy().into_owned(),
            ],
        )
    } else {
        Launch::Structured {
            program,
            args: Some(profile.args.clone()),
            pass_env: Vec::new(),
        }
    })
}

pub fn relay_environment(servers: &[ExternalMcpServer]) -> Vec<(String, String)> {
    let relays: std::collections::BTreeMap<_, _> = servers
        .iter()
        .filter_map(|server| {
            server
                .env
                .iter()
                .find(|(name, _)| name == "TINYEDITOR_MCP_RELAY")
                .map(|(_, v)| (&server.name, v))
        })
        .collect();
    if relays.is_empty() {
        return Vec::new();
    }
    vec![(
        "TINYEDITOR_MCP_RELAYS".into(),
        serde_json::to_string(&relays).expect("string map"),
    )]
}

pub fn granted(profile: Option<&AgentProfile>, id: &str, spec: &McpServerSpec) -> bool {
    !reserved_editor_server(id)
        && spec.enabled.unwrap_or(true)
        && profile
            .is_none_or(|p| spec.enabled == Some(true) && p.mcp_servers.iter().any(|s| s == id))
}

pub fn server_connector(
    exe: &Path,
    home: &Path,
    id: &str,
    spec: &McpServerSpec,
) -> ExternalMcpServer {
    ExternalMcpServer {
        name: id.to_owned(),
        command: exe.to_string_lossy().into_owned(),
        args: vec![
            "--mcp-server".into(),
            id.to_owned(),
            revision(spec),
            home.to_string_lossy().into_owned(),
        ],
        env: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_arguments_carry_only_metadata_and_explicit_profile_grants() {
        let mut spec = McpServerSpec {
            command: "example".into(),
            ..McpServerSpec::default()
        };
        spec.env
            .insert("FIXTURE_KEY".into(), "sensitive-fixture".into());
        let mut profile = AgentProfile::default();
        assert!(!granted(Some(&profile), "service", &spec));
        spec.enabled = Some(true);
        assert!(!granted(Some(&profile), "service", &spec));
        profile.mcp_servers.push("service".into());
        assert!(granted(Some(&profile), "service", &spec));
        let connector = server_connector(
            Path::new("/tinyeditor"),
            Path::new("/home"),
            "service",
            &spec,
        );
        assert!(connector.env.is_empty());
        assert!(
            !connector
                .args
                .iter()
                .any(|a| a.contains("sensitive-fixture"))
        );
        spec.enabled = Some(false);
        assert!(!granted(Some(&profile), "service", &spec));
    }
}
