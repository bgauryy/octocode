//! Launch-only MCP overlays; never edit a vendor's personal or project configuration.
use super::{Provider, Request};
use crate::cli::connect::terminal_mcp::Vendor;
use anyhow::{Context, Result};
use serde_json::{Map, json};
use std::process::Command;

pub(super) fn configure(
    request: &Request,
    command: &mut Command,
) -> Result<Option<tempfile::TempDir>> {
    // Baseline first: overlays added below must survive environment scrubbing.
    crate::child_env::baseline(command);
    let stored = match (&request.key_ref, request.auth) {
        (Some(reference), tiny_config::CliAuth::ApiKey) => {
            let executable = request.provider.executable();
            tiny_config::read_cli_key(&request.home, executable, reference)
                .context("Could not read the CLI's API key from the OS credential store")?
        }
        _ => None,
    };
    let variable = request.provider.key_variable();
    credentials(request, command, |name| {
        let stored = stored.as_deref().filter(|_| name == variable);
        stored.map(Into::into).or_else(|| std::env::var_os(name))
    })?;
    if request.provider == Provider::OpenCode {
        command.env(
            "OPENCODE_CONFIG_CONTENT",
            opencode_overlay(request).to_string(),
        );
        return Ok(None);
    }
    let Some(socket) = &request.socket else {
        return Ok(None);
    };
    if matches!(request.provider, Provider::Claude | Provider::Codex) {
        let vendor = if request.provider == Provider::Claude {
            Vendor::Claude
        } else {
            Vendor::Codex
        };
        command.args(vendor.launch_args(&[], &request.launcher, socket, &request.servers)?);
        return Ok(None);
    }
    // Antigravity has no per-launch MCP setting; it reads its own MCP configuration.
    if request.provider != Provider::Cursor {
        return Ok(None);
    }
    let editor = crate::acp::editor_servers(&request.launcher, Some(socket));
    let servers: Map<_, _> = request
        .servers
        .iter()
        .chain(&editor)
        .map(|server| {
            (
                server.name.clone(),
                json!({
                    "command":server.command, "args":server.args,
                    "env":server.env.iter().cloned().collect::<std::collections::BTreeMap<_,_>>()
                }),
            )
        })
        .collect();
    let run = request.home.join("run");
    std::fs::create_dir_all(&run)?;
    let temp = tempfile::Builder::new()
        .prefix("cli-chat-")
        .tempdir_in(run)?;
    let manifest = temp.path().join(".cursor-plugin");
    std::fs::create_dir(&manifest)?;
    std::fs::write(
        manifest.join("plugin.json"),
        json!({"name":"tinyeditor-session", "version":"1.0.0", "mcpServers":"./mcp.json"})
            .to_string(),
    )?;
    std::fs::write(
        temp.path().join("mcp.json"),
        json!({"mcpServers":servers}).to_string(),
    )?;
    command.arg("--plugin-dir").arg(temp.path());
    Ok(Some(temp))
}

/// The credential a CLI runs on, from `[cli_chat] auth`. The environment is scrubbed first
/// ([`crate::child_env::baseline`]), so only what is set here reaches the CLI:
/// - a subscription sign-in gets no API key at all. Claude's `-p` uses `ANTHROPIC_API_KEY`
///   whenever it is present, billing the key instead of the plan
///   (code.claude.com/docs/en/authentication#authentication-precedence);
/// - API key mode passes the variable that CLI reads. Codex's `exec` reads `CODEX_API_KEY`,
///   not `OPENAI_API_KEY` (openai/codex `codex-rs/login/src/auth/manager.rs`), so an `OpenAI` key
///   is handed over under that name; Antigravity also needs its Gemini provider chosen.
pub(super) fn credentials(
    request: &Request,
    command: &mut Command,
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<()> {
    use tiny_config::CliAuth;
    let mut pass = |name: &str| {
        if let Some(value) = lookup(name) {
            command.env(name, value);
        }
    };
    match (request.provider, request.auth) {
        (provider, CliAuth::Subscription) => {
            for name in sign_in_variables(provider) {
                pass(name);
            }
        }
        // OpenCode routes to many providers; each reads its own variable.
        (Provider::OpenCode, CliAuth::ApiKey) => {
            let names = [
                "OPENCODE_API_KEY",
                "ANTHROPIC_API_KEY",
                "OPENAI_API_KEY",
                "GEMINI_API_KEY",
            ];
            let mut any = false;
            for name in names {
                if let Some(value) = lookup(name) {
                    command.env(name, value);
                    any = true;
                }
            }
            anyhow::ensure!(
                any,
                "OpenCode is set to use an API key, but none is stored and none of {} is set. Store \
                 one in Settings, or switch it to its own sign-in.",
                names.join(", ")
            );
        }
        (provider, CliAuth::ApiKey) => {
            let (read, from): (&str, &[&str]) = match provider {
                Provider::Claude => ("ANTHROPIC_API_KEY", &["ANTHROPIC_API_KEY"]),
                Provider::Codex => ("CODEX_API_KEY", &["CODEX_API_KEY", "OPENAI_API_KEY"]),
                Provider::Cursor => ("CURSOR_API_KEY", &["CURSOR_API_KEY"]),
                Provider::Antigravity => ("GEMINI_API_KEY", &["GEMINI_API_KEY"]),
                // Its several keys are passed by the arm above.
                Provider::OpenCode => return Ok(()),
            };
            let Some(key) = from.iter().find_map(|name| lookup(name)) else {
                anyhow::bail!(
                    "{} is set to use an API key, but none is stored and {} is not set. Store one in \
                     Settings, or switch it to its subscription sign-in.",
                    provider.name(),
                    from.join(" or ")
                );
            };
            if provider == Provider::Codex {
                pass("CODEX_HOME");
            }
            command.env(read, key);
            if provider == Provider::Antigravity {
                command.args(["--settings", r#"{"modelProvider":"gemini"}"#]);
            }
        }
    }
    Ok(())
}

/// The variables a subscription sign-in may need, passed through unchanged: a token Claude
/// reads instead of its stored login, and the folder Codex keeps its login in. The status
/// check ([`super::status`]) sees the same so it reports what a launch would run on.
pub(super) fn sign_in_variables(provider: Provider) -> &'static [&'static str] {
    match provider {
        Provider::Claude => &["CLAUDE_CODE_OAUTH_TOKEN"],
        Provider::Codex => &["CODEX_HOME"],
        Provider::Cursor | Provider::Antigravity | Provider::OpenCode => &[],
    }
}

/// `OpenCode`'s per-launch config (`OPENCODE_CONFIG_CONTENT`, read by a `--standalone` server;
/// the person's own config files are untouched): the editor's and the person's MCP servers as
/// local servers, and under Edit access a grant to edit files, which a headless run would
/// otherwise refuse.
fn opencode_overlay(request: &Request) -> serde_json::Value {
    let editor = request
        .socket
        .as_deref()
        .map(|socket| crate::acp::editor_servers(&request.launcher, Some(socket)))
        .unwrap_or_default();
    let mcp: Map<_, _> = request
        .servers
        .iter()
        .chain(&editor)
        .map(|server| {
            let mut command = vec![server.command.clone()];
            command.extend(server.args.iter().cloned());
            let environment: Map<_, _> = server
                .env
                .iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            (
                server.name.clone(),
                json!({"type":"local","command":command,"environment":environment,"enabled":true}),
            )
        })
        .collect();
    let mut overlay = json!({ "mcp": mcp });
    if request.access == tiny_config::CliAccess::Edit {
        overlay["permission"] = json!({ "edit": "allow" });
    }
    overlay
}
