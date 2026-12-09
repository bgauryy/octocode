//! This app's theme format: a small TOML file.

use anyhow::{Context as _, Result};
use egui::Color32;
use serde::Deserialize;
use tiny_ui::theme::{Theme, is_dark, parse_color};

/// Parses this app's TOML theme format: `name`, `dark`, the color names of [`Theme`], and a
/// `[terminal]` table with `foreground`, `background` and the 16 ANSI names.
pub fn from_toml(text: &str, fallback_name: &str) -> Result<Theme> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        name: Option<String>,
        dark: Option<bool>,
        background: Option<String>,
        panel: Option<String>,
        text: Option<String>,
        weak_text: Option<String>,
        accent: Option<String>,
        border: Option<String>,
        added: Option<String>,
        removed: Option<String>,
        modified: Option<String>,
        ai: Option<String>,
        #[serde(default)]
        terminal: std::collections::BTreeMap<String, String>,
    }
    let file: File = parse_theme_toml(text)?;
    let color = |value: &Option<String>, name: &str, under: Color32| match value {
        None => Ok(None),
        Some(text) => parse_color(text, under)
            .map(Some)
            .with_context(|| format!("`{name}` is not a color: {text}")),
    };
    let background = color(&file.background, "background", Color32::BLACK)?;
    let dark = file.dark.unwrap_or_else(|| background.is_none_or(is_dark));
    let mut theme = Theme::base(dark);
    theme.name = file.name.unwrap_or_else(|| fallback_name.to_owned());
    if let Some(background) = background {
        theme.background = background;
        theme.panel = background;
    }
    let under = theme.background;
    for (value, name, slot) in [
        (&file.panel, "panel", &mut theme.panel),
        (&file.text, "text", &mut theme.text),
        (&file.weak_text, "weak_text", &mut theme.weak_text),
        (&file.accent, "accent", &mut theme.accent),
        (&file.border, "border", &mut theme.border),
        (&file.added, "added", &mut theme.added),
        (&file.removed, "removed", &mut theme.removed),
    ] {
        if let Some(parsed) = color(value, name, under)? {
            *slot = parsed;
        }
    }
    theme.terminal.background = theme.panel;
    theme.terminal.foreground = theme.text;
    for (name, value) in &file.terminal {
        let parsed = parse_color(value, under)
            .with_context(|| format!("`terminal.{name}` is not a color: {value}"))?;
        let slot = match name.as_str() {
            "foreground" => &mut theme.terminal.foreground,
            "background" => &mut theme.terminal.background,
            other => {
                let index = ANSI_NAMES
                    .iter()
                    .position(|ansi| *ansi == other)
                    .with_context(|| format!("`terminal.{other}` is not a terminal color"))?;
                &mut theme.terminal.ansi[index]
            }
        };
        *slot = parsed;
    }
    let yellow = theme.terminal.ansi[3];
    theme.modified = color(&file.modified, "modified", under)?.unwrap_or(yellow);
    // The agent's color, unset: the terminal's magenta, so a theme keeps its own violet.
    let magenta = theme.terminal.ansi[5];
    theme.ai = color(&file.ai, "ai", under)?.unwrap_or(magenta);
    Ok(theme.legible())
}

const ANSI_NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "bright_black",
    "bright_red",
    "bright_green",
    "bright_yellow",
    "bright_blue",
    "bright_magenta",
    "bright_cyan",
    "bright_white",
];

fn parse_theme_toml<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    let table: tiny_core::codec::TomlTable =
        tiny_core::codec::parse_toml(text).map_err(|err| anyhow::anyhow!("{err}"))?;
    let json = toml_to_json(tiny_core::codec::TomlValue::Table(table))?;
    serde_json::from_value(json).map_err(|err| anyhow::anyhow!("{err}"))
}

fn toml_to_json(val: tiny_core::codec::TomlValue) -> Result<serde_json::Value> {
    use tiny_core::codec::TomlValue;
    Ok(match val {
        TomlValue::String(s) => serde_json::Value::String(s),
        TomlValue::Integer(n) => serde_json::Value::Number(n.into()),
        TomlValue::Float(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .context("non-finite float")?,
        TomlValue::Boolean(b) => serde_json::Value::Bool(b),
        TomlValue::Datetime(dt) => serde_json::Value::String(dt.to_string()),
        TomlValue::Array(items) => serde_json::Value::Array(
            items
                .into_iter()
                .map(toml_to_json)
                .collect::<Result<Vec<_>>>()?,
        ),
        TomlValue::Table(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, toml_to_json(v)?);
            }
            serde_json::Value::Object(out)
        }
    })
}
