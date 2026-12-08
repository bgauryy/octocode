//! VS Code color themes, read as data and translated key by key.

use anyhow::{Context as _, Result};
use eframe::egui::Color32;

use super::{Theme, is_dark, parse_color, rgb};

impl Theme {
    /// A VS Code color theme file. Only its `colors` map is used; keys with no counterpart
    /// here are ignored.
    pub fn from_vscode(text: &str, fallback_name: &str) -> Result<Self> {
        let json: serde_json::Value = serde_json::from_str(&tiny_config::strip_jsonc(text))
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        let colors = json
            .get("colors")
            .and_then(|colors| colors.as_object())
            .context("the file has no `colors` map")?;
        let raw = |key: &str| colors.get(key).and_then(|value| value.as_str());
        // The kind decides the fallbacks, so find it first: stated, or from the background.
        let stated = json.get("type").and_then(|kind| kind.as_str());
        let editor_background =
            raw("editor.background").and_then(|text| parse_color(text, Color32::BLACK));
        let dark = match stated {
            Some(kind) => kind.contains("dark") || kind.contains("black"),
            None => editor_background.is_none_or(is_dark),
        };
        let mut theme = Self::base(dark);
        json.get("name")
            .and_then(|name| name.as_str())
            .unwrap_or(fallback_name)
            .clone_into(&mut theme.name);
        if let Some(background) = editor_background {
            theme.background = background;
            theme.panel = background;
        }
        let under = theme.background;
        // The first key of each list that the file sets wins.
        let pick = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| raw(key).and_then(|text| parse_color(text, under)))
        };
        for (keys, slot) in [
            (
                &["sideBar.background", "panel.background"][..],
                &mut theme.panel,
            ),
            (&["editor.foreground", "foreground"], &mut theme.text),
            (
                &["descriptionForeground", "sideBarTitle.foreground"],
                &mut theme.weak_text,
            ),
            (
                &["focusBorder", "button.background", "textLink.foreground"],
                &mut theme.accent,
            ),
            (
                &["sideBar.border", "panel.border", "editorGroup.border"],
                &mut theme.border,
            ),
            (
                &[
                    "gitDecoration.addedResourceForeground",
                    "editorGutter.addedBackground",
                ],
                &mut theme.added,
            ),
            (
                &[
                    "gitDecoration.deletedResourceForeground",
                    "editorGutter.deletedBackground",
                ],
                &mut theme.removed,
            ),
        ] {
            if let Some(color) = pick(keys) {
                *slot = color;
            }
        }
        theme.terminal.background = rgb(pick(&["terminal.background"]).unwrap_or(theme.panel));
        theme.terminal.foreground = rgb(pick(&["terminal.foreground"]).unwrap_or(theme.text));
        if let Some(color) = pick(&["gitDecoration.modifiedResourceForeground"]) {
            theme.modified = color;
        }
        for (index, name) in VSCODE_ANSI.iter().enumerate() {
            if let Some(color) = pick(&[&format!("terminal.ansi{name}")]) {
                theme.terminal.ansi[index] = rgb(color);
            }
        }
        Ok(theme.legible())
    }
}

const VSCODE_ANSI: [&str; 16] = [
    "Black",
    "Red",
    "Green",
    "Yellow",
    "Blue",
    "Magenta",
    "Cyan",
    "White",
    "BrightBlack",
    "BrightRed",
    "BrightGreen",
    "BrightYellow",
    "BrightBlue",
    "BrightMagenta",
    "BrightCyan",
    "BrightWhite",
];
