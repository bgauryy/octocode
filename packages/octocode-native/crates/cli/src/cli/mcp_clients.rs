//! Every supported MCP client, one row each; install and agent management
//! derive all per-client behavior from `CLIENTS`.
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConfigFormat {
    Json,
    Toml,
}

/// Layout of the Octocode server entry a client reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum EntryShape {
    /// `{command, type: "stdio", args, env}`.
    Stdio,
    /// `{command, args, env}` with no transport type.
    Untyped,
    /// `{type: "local", command: [runner, ...args], environment}`.
    Opencode,
}

impl EntryShape {
    pub(super) fn env_key(self) -> &'static str {
        match self {
            Self::Opencode => "environment",
            Self::Stdio | Self::Untyped => "env",
        }
    }
}

/// The boolean a client reads to switch an entry off.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum EnableFlag {
    Enabled,
    Disabled,
}

pub(super) struct ClientSpec {
    pub(super) id: &'static str,
    pub(super) format: ConfigFormat,
    pub(super) shape: EntryShape,
    /// Map that holds the `octocode` entry.
    pub(super) servers: &'static str,
    /// Enable flag verified against the client's published configuration docs.
    pub(super) enable: Option<EnableFlag>,
    /// Workspace config, relative to the working directory.
    pub(super) workspace: Option<&'static str>,
    /// Per-project entries under `projects.<cwd>` of the home config.
    pub(super) local: bool,
    /// Env var that moves the home config somewhere we cannot resolve safely.
    pub(super) config_dir_env: Option<&'static str>,
    home: fn(&Dirs) -> PathBuf,
}

pub(super) struct Dirs {
    pub(super) home: PathBuf,
    pub(super) app_support: PathBuf,
    pub(super) config: PathBuf,
    /// `CODEX_HOME`, which moves Codex's directory.
    pub(super) codex_home: Option<PathBuf>,
}

pub(super) fn zed_settings_path(dirs: &Dirs, windows: bool) -> PathBuf {
    if windows {
        dirs.app_support.join("Zed").join("settings.json")
    } else {
        dirs.config.join("zed").join("settings.json")
    }
}

impl Dirs {
    fn vscode_storage(&self) -> PathBuf {
        self.app_support
            .join("Code")
            .join("User")
            .join("globalStorage")
    }
}

pub(super) static CLIENTS: [ClientSpec; 14] = [
    ClientSpec {
        workspace: Some(".cursor/mcp.json"),
        ..ClientSpec::stdio("cursor", |dirs| dirs.home.join(".cursor").join("mcp.json"))
    },
    ClientSpec {
        ..ClientSpec::stdio("claude-desktop", |dirs| {
            dirs.app_support
                .join("Claude")
                .join("claude_desktop_config.json")
        })
    },
    ClientSpec {
        workspace: Some(".mcp.json"),
        local: true,
        config_dir_env: Some("CLAUDE_CONFIG_DIR"),
        ..ClientSpec::stdio("claude-code", |dirs| dirs.home.join(".claude.json"))
    },
    ClientSpec::stdio("windsurf", |dirs| {
        dirs.home
            .join(".codeium")
            .join("windsurf")
            .join("mcp_config.json")
    }),
    ClientSpec::stdio("trae", |dirs| {
        dirs.app_support.join("Trae").join("mcp.json")
    }),
    ClientSpec::stdio("antigravity", |dirs| {
        dirs.home
            .join(".gemini")
            .join("antigravity")
            .join("mcp_config.json")
    }),
    ClientSpec {
        enable: Some(EnableFlag::Disabled),
        ..ClientSpec::stdio("vscode-cline", |dirs| {
            dirs.vscode_storage()
                .join("saoudrizwan.claude-dev")
                .join("settings")
                .join("cline_mcp_settings.json")
        })
    },
    ClientSpec {
        enable: Some(EnableFlag::Disabled),
        ..ClientSpec::stdio("vscode-roo", |dirs| {
            dirs.vscode_storage()
                .join("rooveterinaryinc.roo-cline")
                .join("settings")
                .join("mcp_settings.json")
        })
    },
    ClientSpec {
        workspace: Some(".continue/mcpServers/octocode.json"),
        ..ClientSpec::stdio("vscode-continue", |dirs| {
            dirs.home
                .join(".continue")
                .join("mcpServers")
                .join("octocode.json")
        })
    },
    ClientSpec {
        shape: EntryShape::Untyped,
        servers: "context_servers",
        ..ClientSpec::stdio("zed", |dirs| zed_settings_path(dirs, cfg!(windows)))
    },
    ClientSpec {
        shape: EntryShape::Opencode,
        servers: "mcp",
        enable: Some(EnableFlag::Enabled),
        ..ClientSpec::stdio("opencode", |dirs| {
            let plain = dirs.config.join("opencode").join("opencode.json");
            let commented = plain.with_extension("jsonc");
            if !plain.exists() && commented.exists() {
                commented
            } else {
                plain
            }
        })
    },
    ClientSpec::stdio("gemini-cli", |dirs| {
        dirs.home.join(".gemini").join("settings.json")
    }),
    ClientSpec {
        enable: Some(EnableFlag::Disabled),
        workspace: Some(".kiro/settings/mcp.json"),
        ..ClientSpec::stdio("kiro", |dirs| {
            dirs.home.join(".kiro").join("settings").join("mcp.json")
        })
    },
    ClientSpec {
        format: ConfigFormat::Toml,
        shape: EntryShape::Untyped,
        servers: "mcp_servers",
        enable: Some(EnableFlag::Enabled),
        workspace: Some(".codex/config.toml"),
        ..ClientSpec::stdio("codex", |dirs| {
            dirs.codex_home
                .clone()
                .unwrap_or_else(|| dirs.home.join(".codex"))
                .join("config.toml")
        })
    },
];

/// The client with this id.
pub(super) fn client(name: &str) -> Option<&'static ClientSpec> {
    CLIENTS.iter().find(|spec| spec.id == name)
}

impl ClientSpec {
    const fn stdio(id: &'static str, home: fn(&Dirs) -> PathBuf) -> Self {
        Self {
            id,
            format: ConfigFormat::Json,
            shape: EntryShape::Stdio,
            servers: "mcpServers",
            enable: None,
            workspace: None,
            local: false,
            config_dir_env: None,
            home,
        }
    }

    pub(super) fn home_path(&self) -> Option<PathBuf> {
        let home = std::env::home_dir()?;
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        Some((self.home)(&Dirs {
            app_support: app_support_dir(&home),
            home,
            config,
            codex_home: std::env::var_os("CODEX_HOME").map(PathBuf::from),
        }))
    }

    pub(super) fn scopes(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once("home")
            .chain(self.workspace.map(|_| "workspace"))
            .chain(self.local.then_some("local"))
    }

    pub(super) fn config_dir_overridden(&self) -> bool {
        self.config_dir_env
            .is_some_and(|name| std::env::var_os(name).is_some())
    }

    /// `[server map, "octocode"]`.
    pub(super) fn server_keys(&self) -> Vec<String> {
        vec![self.servers.to_owned(), "octocode".to_owned()]
    }

    /// OpenCode's V2 layout nests servers under `mcp.servers` with a `disabled` flag.
    pub(super) fn nested_servers(&self, root: &Value) -> bool {
        self.shape == EntryShape::Opencode && root.pointer("/mcp/servers").is_some()
    }
}

fn app_support_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
    }
}

#[cfg(test)]
mod tests;
