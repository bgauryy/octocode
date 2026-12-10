//! The home folder of `tinyeditor`: the settings file a person edits and the state store the
//! app writes.
#![forbid(unsafe_code)]

mod agents;
mod config_file;
pub use config_file::{ConfigFile, PiFolders};
pub mod ipc;
mod profiles;
mod store;
#[cfg(test)]
mod tests;
mod workspace;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub use agents::{
    AgentKind, AgentProfile, ApiPreset, ApiWire, AuthKind, CatalogKey, CatalogLink, CatalogMove,
    CatalogProvider, CatalogSource, CliAccess, CliAuth, CliChatConfig, CredentialState, HookEvent,
    McpConfig, McpServerSpec, McpTransport, PersonalSettings, PiImportNotice, PiImportPlan,
    PiImportReport, PiModelsSource, PiProfileSummary, PiSourceStatus, ReasoningLevel, WasmHook,
    canonical_endpoint, codex_executable, read_cli_key,
};
pub use profiles::{
    DEFAULT_EXCLUDE_GLOBS, RECOMMENDED_MAX_PLUGINS, create_profile, list_profiles,
    resolve_profile_home, sanitize_profile_name,
};

pub use store::{
    COMPACT_THRESHOLD_BYTES, CliCheckpoint, CliHistoryEntry, CliHistoryTurn, EditorCheckpoint,
    FolderTerminals, Grant, MAX_CLI_HISTORY, MAX_RECENT_ENTRIES, MAX_TERMINAL_SNAPSHOTS,
    PLUGIN_STORAGE_BYTES, PluginScope, RecentEntry, RecentKind, SavedTerminal, Session, SessionTab,
    Store, TERMINAL_SNAPSHOT_BYTES,
};
pub use workspace::{
    MAX_WORKSPACE_ROOTS, WorkspaceFolderSpec, WorkspaceSpec, is_workspace_file, strip_jsonc,
};

/// How the top application menu bar is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuBarMode {
    /// Inline `File | Edit | … | Help` above `960 pt`, collapsing to `☰` on narrow windows.
    #[default]
    Auto,
    /// Always show inline top menu items.
    Top,
    /// Always collapse top menu into `☰`.
    Compact,
    /// Hide the top menu row (`Alt` / `Cmd+Shift+P` still open commands).
    Off,
}

/// How the configured legacy coding agent talks to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentProtocol {
    /// The agent runs in a terminal tab and reaches the window through `tinyeditor --mcp`.
    #[default]
    Terminal,
    /// The agent speaks the Agent Client Protocol to a panel of the window.
    Acp,
}

/// The `[agent]` table: whether coding agents may reach the window, and the agent it starts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    pub mcp: bool,
    pub command: Option<String>,
    pub protocol: AgentProtocol,
    pub max_concurrent_builds: usize,
    pub exec_idle_timeout_secs: u64,
    pub default_profile: Option<String>,
    pub profiles: BTreeMap<String, AgentProfile>,
    pub pi_models: PiModelsSource,
    /// A chat that finishes a turn, fails or needs an approval while the window is in the
    /// background tells the system's notifications (`true` by default).
    pub notify_when_unfocused: bool,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            mcp: true,
            command: None,
            protocol: AgentProtocol::default(),
            max_concurrent_builds: 2,
            exec_idle_timeout_secs: 120,
            default_profile: None,
            profiles: BTreeMap::new(),
            pi_models: PiModelsSource::default(),
            notify_when_unfocused: true,
        }
    }
}

/// The `[plugins]` and `[plugins.<id>]` settings in `config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Optional catalog `URL` override (`default`: `bgauryy/tiny-editor` formal index).
    pub registry_url: Option<String>,
    /// Extra `Ed25519` public keys (`base64`) trusted as publisher roots.
    pub trusted_keys: Vec<String>,
    /// Per-plugin `[plugins.<id>]` user settings read via `config.get`.
    #[serde(flatten)]
    pub settings: BTreeMap<String, toml::Value>,
}

impl PluginsConfig {
    /// Reads `[plugins.<plugin_id>].<key>` as `serde_json::Value` for `config.get`.
    pub fn plugin_setting(&self, plugin_id: &str, key: &str) -> Option<serde_json::Value> {
        let val = self.settings.get(plugin_id)?.as_table()?.get(key)?;
        serde_json::to_value(val).ok()
    }
}

impl AgentConfig {
    /// Validates the named profiles and their default selection.
    pub fn validate(&self) -> Result<()> {
        // The default may name a profile a models.json links; linking drops it when none does.
        if let Some(default) = &self.default_profile
            && sanitize_profile_name(default).ok().as_ref() != Some(default)
        {
            bail!("the default agent profile must be a profile name");
        }
        for (id, profile) in &self.profiles {
            if sanitize_profile_name(id)? != *id {
                bail!("profile IDs cannot contain whitespace");
            }
            profile
                .validate()
                .map_err(|err| anyhow::anyhow!("invalid agent profile {id}: {err}"))?;
        }
        Ok(())
    }
}

/// The home folder: `TINYEDITOR_HOME`, else `.tinyeditor` in the user's home folder.
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("TINYEDITOR_HOME") {
        return PathBuf::from(dir);
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".tinyeditor")
}

pub(crate) fn set_private_dir_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub(crate) fn set_private_file_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Creates the home folder and its sub-folders with private owner-only permissions (`0700`).
pub fn ensure_home(home: &Path) -> Result<()> {
    for dir in [home.to_owned(), home.join("themes"), home.join("plugins")] {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
        set_private_dir_mode(&dir);
    }
    Ok(())
}

/// The settings of `config.toml`. Every key is optional.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each top-level boolean maps 1:1 to a user-toggleable setting in config.toml"
)]
pub struct Config {
    pub theme: Option<String>,
    pub font_size: f32,
    pub shell: Option<String>,
    pub scrollback: usize,
    pub refresh_min_secs: u64,
    pub autosave_ms: u64,
    pub menu_bar: MenuBarMode,
    pub startup_welcome: bool,
    pub workspace_warm_lsp: usize,
    pub workspace_lsp_idle_secs: u64,
    pub lsp_max_rss_mb: usize,
    pub bracket_colorization: bool,
    pub bracket_guides: bool,
    pub linked_editing: bool,
    /// Typing an opening bracket or quote adds its closer, and wraps a selection.
    pub auto_closing_brackets: bool,
    pub sticky_scroll: bool,
    pub inlay_hints: bool,
    pub error_lens: bool,
    pub error_lens_max_problems: usize,
    pub update_imports_on_rename: bool,
    pub exclude_globs: Vec<String>,
    pub tasks: BTreeMap<String, String>,
    pub lsp: BTreeMap<String, String>,
    pub agent: AgentConfig,
    /// Personal stdio and HTTP MCP server definitions.
    pub mcp: McpConfig,
    /// `[cli_chat]`: access, MCP servers and arguments for the CLI side of the agent panel.
    pub cli_chat: CliChatConfig,
    /// `[plugins]` and `[plugins.<id>]` tables.
    pub plugins: PluginsConfig,
    /// `[keys]` user shortcut overrides (`command_id -> chord`).
    pub keys: BTreeMap<String, String>,
}

impl Config {
    pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=32.0;
    pub const MAX_WARM_LSP_SLOTS: usize = 8;
    const KEYS: [&str; 28] = [
        "theme",
        "font_size",
        "shell",
        "scrollback",
        "refresh_min_secs",
        "autosave_ms",
        "menu_bar",
        "startup_welcome",
        "workspace_warm_lsp",
        "workspace_lsp_idle_secs",
        "lsp_max_rss_mb",
        "bracket_colorization",
        "bracket_guides",
        "linked_editing",
        "auto_closing_brackets",
        "sticky_scroll",
        "inlay_hints",
        "error_lens",
        "error_lens_max_problems",
        "update_imports_on_rename",
        "exclude_globs",
        "tasks",
        "lsp",
        "agent",
        "mcp",
        "cli_chat",
        "plugins",
        "keys",
    ];

    /// Parses the text of a settings file. Unknown top-level keys are returned in the second value.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>)> {
        let table: toml::Table = text.parse().map_err(|err: toml::de::Error| {
            let line = settings_error_line(text, &err);
            anyhow::anyhow!("invalid settings TOML at line {line}")
        })?;
        let unknown = table
            .keys()
            .filter(|key| !Self::KEYS.contains(&key.as_str()))
            .cloned()
            .collect();
        let mut config: Self = toml::from_str(text).map_err(|err: toml::de::Error| {
            // Compute a source span only on the diagnostic path. Never echo a credential line.
            let line = settings_error_line(text, &err);
            let key = text
                .lines()
                .nth(line - 1)
                .and_then(|source| source.split_once('='))
                .map(|(key, _)| key.trim())
                .filter(|key| Self::KEYS.contains(key) || *key == "protocol");
            match key {
                Some(key) => anyhow::anyhow!("invalid settings value for {key} at line {line}"),
                None => anyhow::anyhow!("invalid settings value at line {line}"),
            }
        })?;
        config.font_size = config
            .font_size
            .clamp(*Self::FONT_SIZES.start(), *Self::FONT_SIZES.end());
        config.refresh_min_secs = config.refresh_min_secs.max(1);
        config.workspace_warm_lsp = config.workspace_warm_lsp.min(Self::MAX_WARM_LSP_SLOTS);
        config.workspace_lsp_idle_secs = config.workspace_lsp_idle_secs.max(30);
        config.lsp_max_rss_mb = config.lsp_max_rss_mb.clamp(256, 65_536);
        config.error_lens_max_problems = config.error_lens_max_problems.clamp(1, 200);
        config.agent.max_concurrent_builds = config.agent.max_concurrent_builds.clamp(1, 8);
        config.agent.exec_idle_timeout_secs = config.agent.exec_idle_timeout_secs.max(5);
        config.agent.validate()?;
        config.mcp.validate()?;
        Ok((config, unknown))
    }
}

fn settings_error_line(text: &str, error: &toml::de::Error) -> usize {
    let offset = error.span().map_or(0, |span| span.start);
    text.as_bytes()
        .iter()
        .take(offset)
        .filter(|&&byte| byte == b'\n')
        .count()
        + 1
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: None,
            font_size: 13.0,
            shell: None,
            scrollback: 10_000,
            refresh_min_secs: 2,
            autosave_ms: 1000,
            menu_bar: MenuBarMode::Auto,
            startup_welcome: true,
            workspace_warm_lsp: 2,
            workspace_lsp_idle_secs: 600,
            lsp_max_rss_mb: 4096,
            bracket_colorization: true,
            bracket_guides: true,
            linked_editing: true,
            auto_closing_brackets: true,
            sticky_scroll: true,
            inlay_hints: true,
            error_lens: true,
            error_lens_max_problems: 25,
            update_imports_on_rename: true,
            exclude_globs: DEFAULT_EXCLUDE_GLOBS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            tasks: BTreeMap::new(),
            lsp: BTreeMap::new(),
            agent: AgentConfig::default(),
            mcp: McpConfig::default(),
            cli_chat: CliChatConfig::default(),
            plugins: PluginsConfig::default(),
            keys: BTreeMap::new(),
        }
    }
}
