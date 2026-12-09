//! `manifest_version = 1` package manifest parser and cross-version [`PluginManifest`].

pub mod host_match;
pub(crate) mod legacy;
pub mod types;

use std::collections::HashSet;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

pub use host_match::{
    is_blocked_ssrf_host, is_blocked_ssrf_ip, is_explicit_loopback_host, split_host_port,
    url_matches_host_permissions, validate_host_pattern, wildcard_match,
};
pub use types::{
    AgentContextDecl, AgentDecl, AgentToolDecl, KeyWhen, KeybindingDecl, OnDecl, StatusAlign,
    StatusClick, StatusDecl, TriggerDecl, TriggerKind, ViewDecl, is_valid_plugin_id,
    sanitize_plugin_id,
};

use types::{
    MenuDeclRaw, check_confined_relative_asset, decode_toml_table, is_valid_semver, parse_v1_menus,
};

use crate::data::{AdapterDecl, LanguageDecl, ServerDecl, SnippetDecl};
use crate::{Permission, Placement, PluginCommand, PluginMenu, PluginView};

pub const MANIFEST_V1: u32 = 1;

pub const KNOWN_V1_EVENTS: &[&str] = &[
    "file:opened",
    "file:saved",
    "file:closed",
    "file:created",
    "file:renamed",
    "file:deleted",
    "editor:active-changed",
    "editor:selection-changed",
    "git:status-changed",
    "git:committed",
    "git:branch-switched",
    "action:invoked",
    "ui:notification",
    "ui:view-action",
    "ui:form-submitted",
    "agent:tool-called",
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifestV1 {
    manifest_version: u32,
    id: String,
    name: String,
    version: String,
    description: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    form: Option<String>,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    host_permissions: Vec<String>,
    #[serde(default)]
    trigger: Vec<TriggerDecl>,
    #[serde(default)]
    command: Vec<PluginCommand>,
    #[serde(default)]
    keybinding: Vec<KeybindingDecl>,
    #[serde(default)]
    view: Vec<ViewDecl>,
    #[serde(default)]
    status: Vec<StatusDecl>,
    #[serde(default)]
    menu: Vec<MenuDeclRaw>,
    #[serde(default)]
    on: Vec<OnDecl>,
    #[serde(default)]
    language: Vec<LanguageDecl>,
    #[serde(default)]
    snippet: Vec<SnippetDecl>,
    #[serde(default)]
    server: Vec<ServerDecl>,
    #[serde(default)]
    adapter: Vec<AdapterDecl>,
    #[serde(default)]
    agent: Option<AgentDecl>,
}

/// Normalized manifest across `manifest_version = 1` and legacy `api = 2..4`.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginManifest {
    pub manifest_version: Option<u32>,
    pub legacy_api: Option<u32>,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: Option<String>,
    pub homepage: Option<String>,
    pub icon: Option<String>,
    pub form: Option<String>,
    pub permissions: Vec<Permission>,
    pub host_permissions: Vec<String>,
    pub triggers: Vec<TriggerDecl>,
    pub commands: Vec<PluginCommand>,
    pub keybindings: Vec<KeybindingDecl>,
    pub views: Vec<ViewDecl>,
    pub status: Vec<StatusDecl>,
    pub menus: Vec<PluginMenu>,
    pub menu_targets: Vec<Option<String>>,
    pub subscriptions: Vec<OnDecl>,
    pub languages: Vec<LanguageDecl>,
    pub snippets: Vec<SnippetDecl>,
    pub servers: Vec<ServerDecl>,
    pub adapters: Vec<AdapterDecl>,
    pub agent: AgentDecl,
}

impl PluginManifest {
    /// Parses either `manifest_version = 1` or legacy `api = 2..4` `TOML`.
    pub fn parse_any(text: &str, dir_hint: Option<&str>) -> Result<Self> {
        let probe: toml::Table = toml::from_str(text).map_err(|err| anyhow!("{err}"))?;
        if probe.contains_key("manifest_version") {
            Self::parse_v1_table(probe)
        } else {
            legacy::LegacyManifest::parse(text)?.into_plugin_manifest(dir_hint)
        }
    }

    /// Parses a `manifest_version = 1` `TOML` string and enforces all cross-field invariants.
    pub fn parse_v1(text: &str) -> Result<Self> {
        let table: toml::Table = toml::from_str(text).map_err(|err| anyhow!("{err}"))?;
        Self::parse_v1_table(table)
    }

    fn parse_v1_table(table: toml::Table) -> Result<Self> {
        let raw: RawManifestV1 = decode_toml_table(table)?;
        validate_identity(&raw)?;
        let permissions = parse_v1_permissions(&raw)?;
        let cmd_ids = validate_commands_and_views(&raw)?;
        let (menus, menu_targets) = parse_v1_menus(&raw.menu, &cmd_ids, &permissions)?;
        let agent = validate_events_agent_and_data(&raw, &permissions)?;

        Ok(Self {
            manifest_version: Some(MANIFEST_V1),
            legacy_api: None,
            id: raw.id,
            name: raw.name,
            version: raw.version,
            description: raw.description,
            author: raw.author,
            homepage: raw.homepage,
            icon: raw.icon,
            form: raw.form,
            permissions,
            host_permissions: raw.host_permissions,
            triggers: raw.trigger,
            commands: raw.command,
            keybindings: raw.keybinding,
            views: raw.view,
            status: raw.status,
            menus,
            menu_targets,
            subscriptions: raw.on,
            languages: raw.language,
            snippets: raw.snippet,
            servers: raw.server,
            adapters: raw.adapter,
            agent,
        })
    }

    pub fn module_entries(&self) -> Vec<&'static str> {
        [
            ("`[[command]]`", self.commands.is_empty()),
            ("`[[view]]`", self.views.is_empty()),
            ("`[[status]]`", self.status.is_empty()),
            ("`[[menu]]`", self.menus.is_empty()),
            ("`[[on]]`", self.subscriptions.is_empty()),
            ("`[[agent.tool]]`", self.agent.tool.is_empty()),
        ]
        .into_iter()
        .filter(|(_, empty)| !empty)
        .map(|(what, _)| what)
        .collect()
    }

    pub(crate) fn normalized_views(&self) -> Vec<PluginView> {
        self.views
            .iter()
            .map(|v| PluginView {
                id: v.id.clone(),
                title: v.title.clone(),
                placement: v.placement,
            })
            .collect()
    }

    /// Whether the plugin listens for Source Control status changes (either event name).
    pub fn wants_status_events(&self) -> bool {
        self.wants_event(crate::STATUS_CHANGED) || self.wants_event("git:status-changed")
    }

    pub fn wants_event(&self, event: &str) -> bool {
        self.subscriptions.iter().any(|sub| sub.event == event)
    }
}

fn validate_identity(raw: &RawManifestV1) -> Result<()> {
    if raw.manifest_version != MANIFEST_V1 {
        bail!(
            "unsupported `manifest_version = {}`; expected {MANIFEST_V1}",
            raw.manifest_version
        );
    }
    if !is_valid_plugin_id(&raw.id) {
        bail!(
            "invalid plugin `id` `{}` (expected `^[a-z0-9][a-z0-9_-]{{0,63}}$`)",
            raw.id
        );
    }
    if raw.name.trim().is_empty() {
        bail!("the plugin manifest has no `name`");
    }
    if !is_valid_semver(&raw.version) {
        bail!(
            "invalid `version` `{}` (expected semver `0.1.0`)",
            raw.version
        );
    }
    if raw.description.trim().is_empty() {
        bail!("the plugin manifest has no `description`");
    }
    if let Some(hp) = &raw.homepage
        && !hp.starts_with("https://")
    {
        bail!("`homepage` `{hp}` must start with `https://`");
    }
    if let Some(icon) = &raw.icon
        && (icon.contains('/')
            || std::path::Path::new(icon)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png")))
    {
        check_confined_relative_asset("icon", icon)?;
    }
    if let Some(form) = &raw.form {
        check_confined_relative_asset("form", form)?;
        if !std::path::Path::new(form)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
        {
            bail!("`form` `{form}` must point to a `.html` file under `pages/`");
        }
    }
    Ok(())
}

fn parse_v1_permissions(raw: &RawManifestV1) -> Result<Vec<Permission>> {
    let mut permissions = Vec::with_capacity(raw.permissions.len());
    let mut seen = HashSet::new();
    for name in &raw.permissions {
        let perm = Permission::parse_v1(name)
            .with_context(|| format!("unknown Manifest v1 permission `{name}`"))?;
        if !seen.insert(perm) {
            bail!("duplicate permission `{name}`");
        }
        permissions.push(perm);
    }
    if permissions.contains(&Permission::NetHttp) && raw.host_permissions.is_empty() {
        bail!("permission `net:http` requires non-empty `host_permissions`");
    }
    if !permissions.contains(&Permission::NetHttp) && !raw.host_permissions.is_empty() {
        bail!("`host_permissions` declared without `net:http` in `permissions`");
    }
    for pat in &raw.host_permissions {
        validate_host_pattern(pat)?;
    }
    Ok(permissions)
}

fn validate_commands_and_views(raw: &RawManifestV1) -> Result<HashSet<&str>> {
    if raw.status.len() > 2 {
        bail!("at most 2 `[[status]]` items are allowed per plugin");
    }
    if raw
        .view
        .iter()
        .filter(|v| v.placement == Placement::Rail)
        .count()
        > 1
    {
        bail!("at most 1 `[[view]]` may use `placement = \"rail\"` per plugin");
    }
    let mut cmd_ids = HashSet::new();
    for cmd in &raw.command {
        if cmd.id.trim().is_empty() || cmd.title.trim().is_empty() {
            bail!("every `[[command]]` needs non-empty `id` and `title`");
        }
        if !cmd_ids.insert(cmd.id.as_str()) {
            bail!("duplicate `[[command]]` id `{}`", cmd.id);
        }
    }
    for kb in &raw.keybinding {
        if !cmd_ids.contains(kb.command.as_str()) {
            bail!(
                "`[[keybinding]]` references unknown command `{}`",
                kb.command
            );
        }
    }
    Ok(cmd_ids)
}

fn validate_events_agent_and_data(
    raw: &RawManifestV1,
    permissions: &[Permission],
) -> Result<AgentDecl> {
    if !raw.on.is_empty() && !permissions.contains(&Permission::Events) {
        bail!("`[[on]]` subscriptions require `events` in `permissions`");
    }
    for sub in &raw.on {
        if !KNOWN_V1_EVENTS.contains(&sub.event.as_str()) {
            bail!("unknown `[[on]]` event `{}`", sub.event);
        }
    }
    let agent = raw.agent.clone().unwrap_or_default();
    if (agent.context.is_some() || !agent.tool.is_empty())
        && !permissions.contains(&Permission::Agent)
    {
        bail!("`[agent]` and `[[agent.tool]]` require `agent` in `permissions`");
    }
    let mut tool_names = HashSet::new();
    for tool in &agent.tool {
        let bytes = tool.name.as_bytes();
        let valid_name = !bytes.is_empty()
            && bytes.len() <= 48
            && bytes[0].is_ascii_lowercase()
            && bytes
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_');
        if !valid_name {
            bail!(
                "invalid `[[agent.tool]]` name `{}` (expected `^[a-z][a-z0-9_]{{0,47}}$`)",
                tool.name
            );
        }
        if !tool_names.insert(tool.name.as_str()) {
            bail!("duplicate `[[agent.tool]]` name `{}`", tool.name);
        }
        if !tool.input_schema.is_object() {
            bail!(
                "`[[agent.tool]]` `{}` `input_schema` must be a TOML/JSON table",
                tool.name
            );
        }
    }
    let mut seen_exts = HashSet::new();
    for lang in &raw.language {
        for ext in &lang.extensions {
            if !seen_exts.insert(ext.as_str()) {
                bail!("the extension `{ext}` is in two `[[language]]` entries");
            }
        }
    }
    let mut adapters = HashSet::new();
    for adapter in &raw.adapter {
        if !adapters.insert(&adapter.name) {
            bail!("duplicate adapter `{}`", adapter.name);
        }
    }
    let mut seen_servers = HashSet::new();
    for srv in &raw.server {
        if !seen_servers.insert(srv.name.as_str()) {
            bail!("the `[[server]]` `{}` is declared twice", srv.name);
        }
    }
    Ok(agent)
}
