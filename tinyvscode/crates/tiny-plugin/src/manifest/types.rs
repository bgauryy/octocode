//! Declarative contribution types and identifier validators for `manifest_version = 1`.

use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::host_match::wildcard_match;
use crate::{MenuPlace, Permission, Placement, PluginMenu, ResultMode};
use anyhow::Context as _;
use std::collections::HashSet;

/// Validates a plugin identifier: `^[a-z0-9][a-z0-9_-]{0,63}$`.
pub fn is_valid_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

/// Sanitizes an arbitrary folder or legacy display name into a valid plugin `id`.
pub fn sanitize_plugin_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() || lower == '_' || lower == '-' {
            out.push(lower);
        } else if (ch.is_whitespace() || ch == '.') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '_');
    if trimmed.is_empty() {
        "plugin".to_owned()
    } else if !trimmed.as_bytes()[0].is_ascii_lowercase() && !trimmed.as_bytes()[0].is_ascii_digit()
    {
        format!("p{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn is_valid_semver(v: &str) -> bool {
    let core = v.split('+').next().unwrap_or("");
    let main = core.split('-').next().unwrap_or("");
    let parts: Vec<&str> = main.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn check_confined_relative_asset(field: &str, value: &str) -> Result<()> {
    if value.starts_with('/') || value.contains('\\') {
        bail!("`{field}` path `{value}` must be a relative POSIX path inside the plugin folder");
    }
    for seg in value.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            bail!("`{field}` path `{value}` escapes or has empty segments");
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    Startup,
    Language,
    FileGlob,
    Command,
    View,
    AgentTool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerDecl {
    pub kind: TriggerKind,
    #[serde(default)]
    pub values: Vec<String>,
}

impl TriggerDecl {
    pub fn matches_language(&self, ext: &str) -> bool {
        self.kind == TriggerKind::Language
            && self
                .values
                .iter()
                .any(|v| v.trim_start_matches('.').eq_ignore_ascii_case(ext))
    }

    pub fn matches_file(&self, rel_path: &str) -> bool {
        self.kind == TriggerKind::FileGlob
            && self.values.iter().any(|pat| wildcard_match(pat, rel_path))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyWhen {
    Editor,
    Files,
    Terminal,
    #[default]
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeybindingDecl {
    pub command: String,
    pub key: String,
    #[serde(default)]
    pub when: KeyWhen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewDecl {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub placement: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusAlign {
    Left,
    #[default]
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StatusClick {
    Command {
        command: String,
    },
    ToggleView {
        view: String,
    },
    OpenForm {
        #[serde(default)]
        form: Option<String>,
    },
    Menu {
        menu: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusDecl {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub align: StatusAlign,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub tooltip: Option<String>,
    #[serde(default)]
    pub click: Option<StatusClick>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnDecl {
    pub event: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub glob: Option<String>,
    #[serde(default)]
    pub commands: Vec<String>,
}

impl OnDecl {
    pub fn matches(&self, event: &str, rel_path: Option<&str>, command_id: Option<&str>) -> bool {
        if self.event != event {
            return false;
        }
        if !self.extensions.is_empty() {
            let Some(path) = rel_path else {
                return false;
            };
            let ext = Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            if !self
                .extensions
                .iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext))
            {
                return false;
            }
        }
        if let Some(glob) = &self.glob {
            let Some(path) = rel_path else {
                return false;
            };
            if !wildcard_match(glob, path) {
                return false;
            }
        }
        if !self.commands.is_empty() {
            let Some(cmd) = command_id else {
                return false;
            };
            if !self.commands.iter().any(|c| c == cmd) {
                return false;
            }
        }
        true
    }
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentToolDecl {
    pub name: String,
    pub description: String,
    #[serde(default = "default_true")]
    pub read_only: bool,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentContextDecl {
    pub summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentDecl {
    #[serde(default)]
    pub context: Option<AgentContextDecl>,
    #[serde(default)]
    pub tool: Vec<AgentToolDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MenuDeclRaw {
    #[serde(rename = "where")]
    place: String,
    command: String,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    selection: bool,
    #[serde(default)]
    result: Option<String>,
}

pub(super) fn parse_v1_menus(
    entries: &[MenuDeclRaw],
    cmd_ids: &HashSet<&str>,
    permissions: &[Permission],
) -> Result<(Vec<PluginMenu>, Vec<Option<String>>)> {
    let mut menus = Vec::with_capacity(entries.len());
    let mut targets = Vec::with_capacity(entries.len());
    for entry in entries {
        let place = MenuPlace::parse_v1(&entry.place).with_context(|| {
            format!(
                "the `[[menu]]` for `{}` has an unknown `where`: `{}`",
                entry.command, entry.place
            )
        })?;
        if !cmd_ids.contains(entry.command.as_str()) {
            bail!(
                "a `[[menu]]` names `{}`, which is not a `[[command]]` of this plugin",
                entry.command
            );
        }
        let result = match &entry.result {
            None => ResultMode::default(),
            Some(r) => ResultMode::parse(r).with_context(|| {
                format!(
                    "the `[[menu]]` for `{}` has an unknown `result`: `{r}`",
                    entry.command
                )
            })?,
        };
        if result == ResultMode::Replace {
            if !permissions.contains(&Permission::WriteEditor) {
                bail!(
                    "the `[[menu]]` for `{}` uses `result = \"replace\"` without `write:editor` permission",
                    entry.command
                );
            }
            if place != MenuPlace::Editor {
                bail!(
                    "the `[[menu]]` for `{}`: `result = \"replace\"` requires `where = \"editor\"`",
                    entry.command
                );
            }
        }
        menus.push(PluginMenu {
            place,
            command: entry.command.clone(),
            extensions: entry
                .extensions
                .iter()
                .map(|e| e.trim_start_matches('.').to_lowercase())
                .collect(),
            selection: entry.selection,
            result,
        });
        targets.push(entry.target.clone());
    }
    Ok((menus, targets))
}

pub(crate) fn decode_toml_str<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    let table: toml::Table = toml::from_str(text).map_err(|err| anyhow::anyhow!("{err}"))?;
    decode_toml_table(table)
}

pub(crate) fn decode_toml_table<T: serde::de::DeserializeOwned>(table: toml::Table) -> Result<T> {
    let json = toml_to_json(toml::Value::Table(table))?;
    serde_json::from_value(json).map_err(|err| anyhow::anyhow!("{err}"))
}

fn toml_to_json(val: toml::Value) -> Result<serde_json::Value> {
    Ok(match val {
        toml::Value::String(s) => serde_json::Value::String(s),
        toml::Value::Integer(n) => serde_json::Value::Number(n.into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .ok_or_else(|| anyhow::anyhow!("non-finite float in TOML"))?,
        toml::Value::Boolean(b) => serde_json::Value::Bool(b),
        toml::Value::Datetime(dt) => serde_json::Value::String(dt.to_string()),
        toml::Value::Array(items) => serde_json::Value::Array(
            items
                .into_iter()
                .map(toml_to_json)
                .collect::<Result<Vec<_>>>()?,
        ),
        toml::Value::Table(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, toml_to_json(v)?);
            }
            serde_json::Value::Object(out)
        }
    })
}
