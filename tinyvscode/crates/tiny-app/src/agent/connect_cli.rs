//! Headless connection endpoints. Only the intended consumer resolves its personal credential.
use anyhow::{Context, Result, bail, ensure};
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};
use tiny_agent::direct::Wire;
use tiny_config::{AgentKind, ApiWire, AuthKind, McpServerSpec, McpTransport, PersonalSettings};

pub(crate) fn run(
    mode: &str,
    mut args: impl Iterator<Item = OsString>,
    default_home: &Path,
) -> Result<()> {
    let id = args
        .next()
        .and_then(|s| s.into_string().ok())
        .context("Select a profile or server ID")?;
    let expected = args
        .next()
        .map(OsString::into_string)
        .transpose()
        .map_err(|_| anyhow::anyhow!("Invalid revision"))?;
    let home = args.next().map(std::path::PathBuf::from);
    ensure!(args.next().is_none(), "Unexpected connection arguments");
    let home = home.as_deref().unwrap_or(default_home);
    let settings = PersonalSettings::load(home)?;
    match mode {
        "--agent-terminal" | "--agent-login" => terminal(
            &settings,
            &id,
            expected.as_deref(),
            home,
            mode == "--agent-login",
        ),
        "--agent-api" => api(settings, home, &id, expected.as_deref()),
        "--mcp-server" | "--test-mcp-server" => mcp(
            &settings,
            home,
            &id,
            expected.as_deref(),
            mode == "--test-mcp-server",
        ),
        _ => bail!("Unknown connection mode"),
    }
}

fn terminal(
    settings: &PersonalSettings,
    id: &str,
    expected: Option<&str>,
    home: &Path,
    login: bool,
) -> Result<()> {
    let profile = settings
        .config
        .agent
        .profiles
        .get(id)
        .context("Unknown personal terminal profile")?;
    verify_revision(profile, expected)?;
    let mut cmd = Command::new(profile.program.as_deref().context("Missing executable")?);
    tiny_agent::child_env::baseline(&mut cmd);
    for name in [
        "TERM",
        "COLORTERM",
        "TERM_PROGRAM",
        "SSH_AUTH_SOCK",
        "TINYEDITOR_SOCKET",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    if login {
        let args = super::login::arguments(profile)
            .context("No supported vendor login for this profile")?;
        cmd.current_dir(home).args(args);
    } else {
        ensure!(
            profile.kind == AgentKind::Terminal,
            "Select a terminal profile"
        );
        cmd.args(&profile.args);
    }
    replace_process(cmd)
}

fn api(settings: PersonalSettings, home: &Path, id: &str, expected: Option<&str>) -> Result<()> {
    let p = settings
        .config
        .agent
        .profiles
        .get(id)
        .cloned()
        .context("Unknown personal API profile")?;
    ensure!(
        matches!(p.kind, AgentKind::Api | AgentKind::Codex),
        "Selected profile is not a direct API provider"
    );
    verify_revision(&p, expected)?;
    let key = settings.resolve_profile_secret(id, &p)?;
    let journal = home
        .join("agent-history")
        .join(super::connections::revision(&(
            id,
            &p,
            std::env::current_dir()?.canonicalize()?,
        )));
    let servers = profile_servers(&settings, home, &p)?;
    let http_servers = p
        .mcp_servers
        .iter()
        .filter(|id| {
            settings
                .config
                .mcp
                .servers
                .get(*id)
                .is_some_and(|s| s.transport == McpTransport::StreamableHttp)
        })
        .cloned()
        .collect();
    let bound_profile = p.clone();
    let bound_id = id.to_owned();
    let revalidate = move || settings.resolve_profile_secret(&bound_id, &bound_profile);
    if p.kind == AgentKind::Codex {
        let program = tiny_config::codex_executable(&p)?;
        let model = p
            .default_model
            .as_deref()
            .or_else(|| p.models.first().map(String::as_str))
            .unwrap_or_default();
        return tiny_agent::codex::serve(
            &program,
            &p.args,
            tiny_agent::codex::ModelProfile {
                default: model,
                allowed: &p.models,
            },
            key.context("Codex API-key profile requires a credential")?,
            &journal,
            &servers,
            revalidate,
        );
    }
    tiny_agent::direct::serve(
        api_wire(&p)?,
        p.base_url.clone().context("Missing base URL")?,
        tiny_agent::direct::HarnessConfig {
            http_servers,
            default_model: p
                .default_model
                .clone()
                .or_else(|| p.models.first().cloned())
                .context("Missing model ID")?,
            models: p.models.clone(),
            personal_home: home.to_path_buf(),
        },
        key,
        journal,
        servers,
        revalidate,
    )
}

/// Select the same wire options for Settings probes, delegation and full agent turns.
pub(crate) fn api_wire(profile: &tiny_config::AgentProfile) -> Result<Wire> {
    Ok(match profile.wire.context("Missing API dialect")? {
        ApiWire::OpenAiChat => Wire::OpenAiChat,
        ApiWire::AnthropicMessages => Wire::AnthropicMessages {
            adaptive_thinking: profile.adaptive_thinking,
        },
        ApiWire::GeminiGenerateContent => Wire::GeminiGenerateContent,
    })
}

pub(super) fn profile_servers(
    settings: &PersonalSettings,
    home: &Path,
    p: &tiny_config::AgentProfile,
) -> Result<Vec<tiny_agent::acp::ExternalMcpServer>> {
    let exe = std::env::current_exe()?;
    let relay_map: std::collections::BTreeMap<String, String> =
        match std::env::var("TINYEDITOR_MCP_RELAYS") {
            Ok(value) => serde_json::from_str(&value).context("Invalid connector routing table")?,
            Err(_) => std::collections::BTreeMap::default(),
        };
    Ok(settings
        .config
        .mcp
        .servers
        .iter()
        .filter(|(id, spec)| super::connections::granted(Some(p), id, spec))
        .map(|(id, spec)| {
            let mut conn = super::connections::server_connector(&exe, home, id, spec);
            if spec.auth == AuthKind::Env
                && let Some(endpoint) = relay_map.get(id)
            {
                conn.env
                    .push(("TINYEDITOR_MCP_RELAY".into(), endpoint.clone()));
            }
            conn
        })
        .collect::<Vec<_>>())
}

fn mcp(
    settings: &PersonalSettings,
    home: &Path,
    id: &str,
    expected: Option<&str>,
    test: bool,
) -> Result<()> {
    let spec = settings
        .config
        .mcp
        .servers
        .get(id)
        .context("Unknown personal MCP server")?;
    verify_revision(spec, expected)?;
    ensure!(
        test || spec.enabled.unwrap_or(true),
        "MCP server is disabled"
    );
    match spec.transport {
        McpTransport::Stdio => start_stdio(settings, home, id, spec),
        McpTransport::StreamableHttp => {
            ensure!(
                spec.auth != AuthKind::Oauth,
                "OAuth enrollment is unavailable for this transport"
            );
            if spec.auth == AuthKind::Env
                && let Some(endpoint) = std::env::var_os("TINYEDITOR_MCP_RELAY")
            {
                return super::mcp_relay::connect(Path::new(&endpoint));
            }
            super::remote_mcp::run(spec.url.as_deref().context("Missing MCP URL")?, || {
                if spec.auth == AuthKind::None {
                    verify_revision(
                        &PersonalSettings::load(home)?
                            .config
                            .mcp
                            .servers
                            .get(id)
                            .context("MCP server removed")?,
                        Some(&super::connections::revision(spec)),
                    )?;
                    Ok(None)
                } else {
                    settings.resolve_server_secret(id, spec)
                }
            })
        }
    }
}

fn verify_revision(spec: &impl serde::Serialize, expected: Option<&str>) -> Result<()> {
    if expected.is_some_and(|v| v != super::connections::revision(spec)) {
        bail!("Connection settings changed. Reopen this connection");
    }
    Ok(())
}

fn start_stdio(
    settings: &PersonalSettings,
    home: &Path,
    id: &str,
    spec: &McpServerSpec,
) -> Result<()> {
    let program = if spec.enabled != Some(true) && spec.env_refs.is_empty() {
        std::path::PathBuf::from(&spec.command)
    } else {
        settings.approved_stdio(id, spec)?
    };
    let resolved = if spec.env_refs.is_empty() {
        std::collections::BTreeMap::default()
    } else {
        settings.resolve_server_env(id, spec)?
    };
    let mut cmd = Command::new(&program);
    tiny_agent::child_env::baseline(&mut cmd);
    if !spec.env_refs.is_empty() {
        cmd.current_dir(program.parent().context("Missing executable directory")?);
    }
    cmd.args(&spec.args)
        .envs(&spec.env)
        .envs(resolved)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::null());
    if spec.enabled == Some(true) {
        super::connect_cli_stdio::supervise(cmd, home, id, spec)
    } else {
        replace_process(cmd)
    }
}

pub(super) fn replace_process(mut cmd: Command) -> Result<()> {
    // exec preserves the stdio transport's lifetime and process group.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec()).context("Cannot launch the configured program")
    }
    #[cfg(not(unix))]
    {
        ensure!(
            cmd.status()
                .context("Cannot launch the configured program")?
                .success(),
            "Configured program exited unsuccessfully"
        );
        Ok(())
    }
}
