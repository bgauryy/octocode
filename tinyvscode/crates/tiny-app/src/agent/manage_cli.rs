//! Personal agent settings for a headless operator. Secret input is accepted only on a pipe.
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use tiny_config::{AgentProfile, McpServerSpec, PersonalSettings};

pub(crate) fn run(home: &Path, args: impl Iterator<Item = OsString>) -> Result<()> {
    let words = args
        .map(|s| {
            s.into_string()
                .map_err(|_| anyhow::anyhow!("Invalid command argument"))
        })
        .collect::<Result<Vec<_>>>()?;
    let words = words.iter().map(String::as_str).collect::<Vec<_>>();
    let mut settings = PersonalSettings::load(home)?;
    let result = match words.as_slice() {
        [] | ["list"] => {
            let agents = settings
                .config
                .agent
                .profiles
                .iter()
                .map(|(id, p)| {
                    json!({
                        "id":id,"kind":p.kind,"wire":p.wire,"auth":p.auth,"models":p.models,
                        "defaultModel":p.default_model,"mcpServers":p.mcp_servers
                    })
                })
                .collect::<Vec<_>>();
            let servers=settings.config.mcp.servers.iter().map(|(id,s)|json!({
                "id":id,"transport":s.transport,"auth":s.auth,"enabled":s.enabled.unwrap_or(true)
            })).collect::<Vec<_>>();
            json!({"defaultProfile":settings.config.agent.default_profile,"profiles":agents,"mcpServers":servers})
        }
        ["use", id] => {
            let p = settings
                .config
                .agent
                .profiles
                .get(*id)
                .cloned()
                .context("Unknown profile")?;
            settings.save_profile(id, &p, true)?;
            json!({"defaultProfile":id})
        }
        ["save-profile", id] => {
            let p: AgentProfile = serde_json::from_str(&pipe_input()?)
                .map_err(|_| anyhow::anyhow!("Invalid profile JSON"))?;
            let default = settings.config.agent.default_profile.as_deref() == Some(*id);
            settings.save_profile(id, &p, default)?;
            json!({"saved":id})
        }
        ["save-server", id] => {
            let server: McpServerSpec = serde_json::from_str(&pipe_input()?)
                .map_err(|_| anyhow::anyhow!("Invalid MCP server JSON"))?;
            ensure!(
                server.env.is_empty(),
                "Use credential references for new server environment values"
            );
            settings.save_server(id, &server)?;
            json!({"saved":id})
        }
        ["set-key", "profile", id] => {
            settings.rotate_profile_secret(id, pipe_input()?.trim_end_matches(['\r', '\n']))?;
            json!({"updated":id})
        }
        ["set-key", "server", id] => {
            settings.rotate_server_secret(id, pipe_input()?.trim_end_matches(['\r', '\n']))?;
            json!({"updated":id})
        }
        ["set-key", "server-env", id, var] => {
            settings.rotate_server_env_secret(
                id,
                var,
                pipe_input()?.trim_end_matches(['\r', '\n']),
            )?;
            json!({"updated":id})
        }
        ["remove-profile", id] => {
            settings.remove_profile(id)?;
            json!({"removed":id})
        }
        ["remove-server", id] => {
            settings.remove_server(id)?;
            json!({"removed":id})
        }
        _ => bail!(
            "Use --agents list, use ID, save-profile ID, save-server ID, remove-profile ID, remove-server ID or set-key profile|server|server-env ID [VARIABLE]"
        ),
    };
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &result)?;
    writeln!(out)?;
    Ok(())
}

fn pipe_input() -> Result<String> {
    let input = std::io::stdin().lock();
    ensure!(
        !input.is_terminal(),
        "Supply the value on a private stdin pipe"
    );
    let mut text = String::new();
    input
        .take(tiny_agent::rpc::MAX_LINE_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() <= tiny_agent::rpc::MAX_LINE_BYTES,
        "Settings input exceeds the supported size"
    );
    Ok(text)
}
