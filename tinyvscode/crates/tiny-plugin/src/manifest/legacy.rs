//! Legacy `api = 2..4` `plugin.toml` parser and normalizer into [`PluginManifest`].

use std::collections::HashSet;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

use super::types::{AgentDecl, OnDecl, StatusAlign, StatusDecl, ViewDecl};
use super::{PluginManifest, sanitize_plugin_id};
use crate::data::{LanguageDecl, ServerDecl};
use crate::{
    API, LANGUAGE_API, MENU_API, MenuPlace, NOTIFICATION, OLDEST_API, Permission, Placement,
    PluginCommand, PluginMenu, PluginView, ResultMode,
};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct ViewEntry {
    id: String,
    #[serde(default)]
    title: String,
    placement: Option<Placement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Subscription {
    event: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuEntry {
    #[serde(rename = "where")]
    place: String,
    command: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    selection: bool,
    result: Option<String>,
}

/// Legacy `plugin.toml` (`api = 2..4`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LegacyManifest {
    pub(crate) name: String,
    pub(crate) api: u32,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default, rename = "command")]
    pub(crate) commands: Vec<PluginCommand>,
    #[serde(default, rename = "view")]
    views: Vec<ViewEntry>,
    #[serde(default, rename = "status")]
    pub(crate) status: Vec<PluginView>,
    #[serde(default, rename = "on")]
    subscriptions: Vec<Subscription>,
    #[serde(default, rename = "menu")]
    menus: Vec<MenuEntry>,
    #[serde(default, rename = "language")]
    pub(crate) languages: Vec<LanguageDecl>,
    #[serde(default, rename = "server")]
    pub(crate) servers: Vec<ServerDecl>,
}

impl LegacyManifest {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let manifest: Self = toml::from_str(text).map_err(|err| anyhow!("{err}"))?;
        if manifest.name.trim().is_empty() {
            bail!("the plugin manifest has no name");
        }
        if !(OLDEST_API..=API).contains(&manifest.api) {
            bail!(
                "the plugin speaks interface {}; this version speaks {OLDEST_API} to {API}",
                manifest.api
            );
        }
        manifest.permissions()?;
        manifest.menus()?;
        manifest.check_interface_4()?;
        Ok(manifest)
    }

    fn check_interface_4(&self) -> Result<()> {
        let newer = [
            ("`[[language]]`", !self.languages.is_empty()),
            ("`[[server]]`", !self.servers.is_empty()),
            (
                "`placement` on a `[[view]]`",
                self.views.iter().any(|view| view.placement.is_some()),
            ),
            (
                "`[[on]] event = \"notification\"`",
                self.wants(NOTIFICATION),
            ),
        ];
        if self.api < LANGUAGE_API
            && let Some((what, _)) = newer.iter().find(|(_, used)| *used)
        {
            bail!(
                "{what} needs `api = {LANGUAGE_API}`; the manifest says {}",
                self.api
            );
        }
        let mut extensions = HashSet::new();
        for extension in self.languages.iter().flat_map(|l| &l.extensions) {
            if !extensions.insert(extension) {
                bail!("the extension `{extension}` is in two `[[language]]` entries");
            }
        }
        let mut names = HashSet::new();
        for server in &self.servers {
            if !names.insert(&server.name) {
                bail!("the `[[server]]` `{}` is declared twice", server.name);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn views(&self) -> Vec<PluginView> {
        self.views
            .iter()
            .map(|view| PluginView {
                id: view.id.clone(),
                title: view.title.clone(),
                placement: view.placement.unwrap_or_default(),
            })
            .collect()
    }

    pub(crate) fn menus(&self) -> Result<Vec<PluginMenu>> {
        if !self.menus.is_empty() && self.api < MENU_API {
            bail!(
                "`[[menu]]` needs `api = {MENU_API}`; the manifest says {}",
                self.api
            );
        }
        let permissions = self.permissions()?;
        self.menus
            .iter()
            .map(|entry| self.parse_one_menu(entry, &permissions))
            .collect()
    }

    fn parse_one_menu(&self, entry: &MenuEntry, permissions: &[Permission]) -> Result<PluginMenu> {
        let command = &entry.command;
        let place = MenuPlace::parse(&entry.place).with_context(|| {
            format!(
                "the `[[menu]]` for `{command}` has an unknown `where`: `{}`",
                entry.place
            )
        })?;
        if !self.commands.iter().any(|known| known.id == *command) {
            bail!("a `[[menu]]` names `{command}`, which is not a `[[command]]` of this plugin");
        }
        let result = match &entry.result {
            None => ResultMode::default(),
            Some(name) => ResultMode::parse(name).with_context(|| {
                format!("the `[[menu]]` for `{command}` has an unknown `result`: `{name}`")
            })?,
        };
        if result == ResultMode::Replace {
            let needed = Permission::WriteSelection;
            if !permissions.contains(&needed) {
                bail!(
                    "the `[[menu]]` for `{command}` replaces the selection without the `{}` permission",
                    needed.name()
                );
            }
            if place != MenuPlace::Editor {
                bail!(
                    "the `[[menu]]` for `{command}`: `result = \"replace\"` is for `where = \"editor\"`"
                );
            }
        }
        Ok(PluginMenu {
            place,
            command: command.clone(),
            extensions: entry
                .extensions
                .iter()
                .map(|ext| ext.trim_start_matches('.').to_lowercase())
                .collect(),
            selection: entry.selection,
            result,
        })
    }

    pub(crate) fn permissions(&self) -> Result<Vec<Permission>> {
        self.permissions
            .iter()
            .map(|name| {
                let permission = Permission::parse(name)
                    .with_context(|| format!("unknown permission `{name}`"))?;
                if self.api < permission.api() {
                    bail!(
                        "the permission `{name}` needs `api = {}`; the manifest says {}",
                        permission.api(),
                        self.api
                    );
                }
                Ok(permission)
            })
            .collect()
    }

    pub(crate) fn wants(&self, event: &str) -> bool {
        self.subscriptions.iter().any(|on| on.event == event)
    }

    pub(crate) fn into_plugin_manifest(self, dir_hint: Option<&str>) -> Result<PluginManifest> {
        let permissions = self.permissions()?;
        let menus = self.menus()?;
        let menu_targets = vec![None; menus.len()];
        let id = sanitize_plugin_id(dir_hint.unwrap_or(&self.name));
        let views = self
            .views
            .into_iter()
            .map(|v| ViewDecl {
                id: v.id,
                title: v.title,
                icon: None,
                placement: v.placement.unwrap_or_default(),
            })
            .collect();
        let status = self
            .status
            .into_iter()
            .map(|s| StatusDecl {
                id: s.id,
                title: s.title,
                align: StatusAlign::Right,
                priority: 0,
                tooltip: None,
                click: None,
            })
            .collect();
        let subscriptions = self
            .subscriptions
            .into_iter()
            .map(|s| OnDecl {
                event: s.event,
                extensions: Vec::new(),
                glob: None,
                commands: Vec::new(),
            })
            .collect();

        Ok(PluginManifest {
            manifest_version: None,
            legacy_api: Some(self.api),
            id,
            name: self.name,
            version: "0.0.0".to_owned(),
            description: String::new(),
            author: None,
            homepage: None,
            icon: None,
            form: None,
            permissions,
            host_permissions: Vec::new(),
            triggers: Vec::new(),
            commands: self.commands,
            keybindings: Vec::new(),
            views,
            status,
            menus,
            menu_targets,
            subscriptions,
            languages: self.languages,
            snippets: Vec::new(),
            adapters: Vec::new(),
            servers: self.servers,
            agent: AgentDecl::default(),
        })
    }
}
