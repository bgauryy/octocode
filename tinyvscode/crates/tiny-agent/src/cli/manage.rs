//! Personal agent settings for a headless operator. Secret input is accepted only on a pipe.
use anyhow::{Result, bail, ensure};
use serde_json::json;
use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use tiny_config::{AgentProfile, McpServerSpec, PersonalSettings};

pub fn run(home: &Path, args: impl Iterator<Item = OsString>) -> Result<()> {
    let words = args
        .map(|s| {
            s.into_string()
                .map_err(|_| anyhow::anyhow!("Invalid command argument"))
        })
        .collect::<Result<Vec<_>>>()?;
    let refs = words.iter().map(String::as_str).collect::<Vec<_>>();
    let mut settings = PersonalSettings::load(home)?;
    let result = dispatch(&mut settings, &refs)?;
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &result)?;
    writeln!(out)?;
    Ok(())
}

fn list_snapshot(settings: &PersonalSettings) -> serde_json::Value {
    let agents = settings
        .config
        .agent
        .profiles
        .iter()
        .map(|(id, p)| {
            json!({
                "id":id,"source":if settings.is_pi_profile(id) {"pi"} else {"personal"},"kind":p.kind,"wire":p.wire,"auth":p.auth,"models":p.models,
                "defaultModel":p.default_model,"adaptiveThinking":p.adaptive_thinking,"anthropicCacheOneHour":p.anthropic_cache_one_hour,
                "maxTurnInputTokens":p.max_turn_input_tokens,"maxTurnRequests":p.max_turn_requests,"reasoning":p.reasoning,"maxOutputTokens":p.max_output_tokens,"mcpServers":p.mcp_servers
            })
        })
        .collect::<Vec<_>>();
    let servers = settings
        .config
        .mcp
        .servers
        .iter()
        .map(|(id, s)| {
            json!({
                "id":id,"transport":s.transport,"auth":s.auth,"enabled":s.enabled.unwrap_or(true)
            })
        })
        .collect::<Vec<_>>();
    json!({"defaultProfile":settings.config.agent.default_profile,"profiles":agents,"mcpServers":servers})
}

fn dispatch(settings: &mut PersonalSettings, words: &[&str]) -> Result<serde_json::Value> {
    Ok(match words {
        [] | ["list"] => list_snapshot(settings),
        ["use", id] => {
            settings.set_default_profile(id)?;
            json!({"defaultProfile":id})
        }
        ["preview-workspace-providers"] => {
            let plan = crate::workspace_providers::preview(settings, &std::env::current_dir()?)?;
            json!({"reviewId":plan.review_id(),"report":plan.report()})
        }
        ["import-workspace-providers", reviewed] => serde_json::to_value(
            crate::workspace_providers::import(settings, &std::env::current_dir()?, reviewed)?,
        )?,
        ["workspace-mcp"] => {
            let catalog = crate::workspace_mcp::inspect(&std::env::current_dir()?)?;
            let models = crate::workspace_mcp::model_preferences(&std::env::current_dir()?)?;
            json!({"servers":catalog.servers.iter().map(|s| &s.id).collect::<Vec<_>>(),"workspaceModelReferences":models,"notices":catalog.notices})
        }
        ["pi-source", rest @ ..] => pi_source(settings, rest)?,
        ["import-pi", file] => {
            let preview = settings.preview_pi_import(Path::new(file))?;
            serde_json::to_value(settings.apply_pi_import(preview)?)?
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
            "Use --agents list, workspace-mcp, preview-workspace-providers, import-workspace-providers REVIEW_ID, use ID, pi-source [on|off|default|set FILE], import-pi FILE, save-profile ID, save-server ID, remove-profile ID, remove-server ID or set-key profile|server|server-env ID [VARIABLE]"
        ),
    })
}

fn pi_source(settings: &mut PersonalSettings, args: &[&str]) -> Result<serde_json::Value> {
    let mut source = settings.config.agent.pi_models.clone();
    match args {
        [] => {}
        ["on"] => source.enabled = true,
        ["off"] => source.enabled = false,
        ["default"] => source.path = None,
        ["set", path] if !path.trim().is_empty() => source.path = Some((*path).into()),
        _ => bail!("Usage: --agents pi-source [on|off|default|set FILE]"),
    }
    if !args.is_empty() {
        settings.set_pi_models(&source)?;
    }
    Ok(json!({
        "enabled": source.enabled,
        "path": source.resolved_path(),
        "customPath": source.path,
        "error": settings.pi_source_error,
        "profiles": settings.config.agent.profiles.keys().filter(|id| settings.is_pi_profile(id)).collect::<Vec<_>>()
    }))
}

fn pipe_input() -> Result<String> {
    let input = std::io::stdin().lock();
    ensure!(
        !input.is_terminal(),
        "Supply the value on a private stdin pipe"
    );
    let mut text = String::new();
    input
        .take(crate::rpc::MAX_LINE_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() <= crate::rpc::MAX_LINE_BYTES,
        "Settings input exceeds the supported size"
    );
    Ok(text)
}
