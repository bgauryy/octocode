//! `--install`: takes the themes out of a VS Code extension.
//!
//! An extension is a folder, or a `.vsix` file (a zip whose content sits under
//! `extension/`). Its `package.json` lists color themes under `contributes.themes`; each
//! listed file is copied into `~/.tinyeditor/themes/`. Nothing from the extension is run:
//! this reads two kinds of JSON file and writes copies.

use std::io::Read;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail};

use crate::look::theme::{Theme, strip_jsonc};

/// The largest file taken from an extension.
const MAX_FILE_BYTES: u64 = 4 << 20;

/// Where an extension's files come from.
enum Source {
    Folder(std::path::PathBuf),
    Vsix(zip::ZipArchive<std::fs::File>),
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        if path.is_dir() {
            return Ok(Self::Folder(path.to_owned()));
        }
        let file = std::fs::File::open(path)
            .with_context(|| format!("could not open {}", path.display()))?;
        let archive = zip::ZipArchive::new(file)
            .map_err(|err| anyhow::anyhow!("{} is not a .vsix file: {err}", path.display()))?;
        Ok(Self::Vsix(archive))
    }

    /// Reads a file by its path inside the extension.
    fn read(&mut self, relative: &str) -> Result<String> {
        let relative = relative.trim_start_matches("./");
        let inside = Path::new(relative);
        if !inside
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            bail!("`{relative}` points outside the extension");
        }
        let mut text = String::new();
        match self {
            Self::Folder(root) => {
                let path = root.join(inside);
                let size = std::fs::metadata(&path)
                    .with_context(|| format!("the extension has no {relative}"))?
                    .len();
                if size > MAX_FILE_BYTES {
                    bail!("{relative} is too large");
                }
                text = std::fs::read_to_string(&path)
                    .with_context(|| format!("could not read {relative}"))?;
            }
            Self::Vsix(archive) => {
                let name = format!("extension/{}", relative.replace('\\', "/"));
                let entry = archive
                    .by_name(&name)
                    .map_err(|_| anyhow::anyhow!("the extension has no {relative}"))?;
                if entry.size() > MAX_FILE_BYTES {
                    bail!("{relative} is too large");
                }
                // The size in a zip header is a claim; the limit holds whatever it says.
                entry
                    .take(MAX_FILE_BYTES)
                    .read_to_string(&mut text)
                    .with_context(|| format!("could not read {relative}"))?;
            }
        }
        Ok(text)
    }
}

/// A file name made from a theme's label: letters, digits, `-`, `_`, `.` and spaces stay.
fn file_name(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "theme".to_owned()
    } else {
        cleaned
    }
}

/// Copies the color themes of the extension at `source` into `themes_dir`. Returns the name
/// of each installed theme, which is what `theme = "…"` in the settings takes.
pub fn install(source: &Path, themes_dir: &Path) -> Result<Vec<String>> {
    let mut extension = Source::open(source)?;
    let package: serde_json::Value = serde_json::from_str(&extension.read("package.json")?)
        .context("the extension's package.json is not JSON")?;
    let listed = package
        .pointer("/contributes/themes")
        .and_then(|themes| themes.as_array())
        .filter(|themes| !themes.is_empty())
        .context("the extension contributes no color themes; only themes can be installed")?;

    std::fs::create_dir_all(themes_dir)
        .with_context(|| format!("could not create {}", themes_dir.display()))?;
    let mut installed = Vec::new();
    for entry in listed {
        let path = entry
            .get("path")
            .and_then(|path| path.as_str())
            .context("a theme entry has no path")?;
        let label = entry
            .get("label")
            .or_else(|| entry.get("id"))
            .and_then(|label| label.as_str())
            .unwrap_or("theme");
        let text = extension.read(path)?;
        // Checked before it is written: a file that is not a theme is not installed.
        let theme = Theme::from_vscode(&text, label)
            .with_context(|| format!("{path} is not a color theme this app can read"))?;
        // The copy is named after the label, the name the settings file uses, and states
        // its kind, which VS Code keeps in package.json (`uiTheme`) and not in the file.
        let mut json: serde_json::Value = serde_json::from_str(&strip_jsonc(&text))?;
        if let Some(object) = json.as_object_mut() {
            object.insert("name".to_owned(), label.into());
            let dark = match entry.get("uiTheme").and_then(|kind| kind.as_str()) {
                Some(kind) => kind.contains("dark") || kind.contains("black"),
                None => theme.dark,
            };
            object
                .entry("type")
                .or_insert_with(|| if dark { "dark" } else { "light" }.into());
        }
        let target = themes_dir.join(format!("{}.json", file_name(label)));
        std::fs::write(&target, serde_json::to_string_pretty(&json)?)
            .with_context(|| format!("could not write {}", target.display()))?;
        installed.push(label.to_owned());
    }
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::look::theme::Themes;

    const PACKAGE: &str = r#"{
        "name": "owl",
        "main": "./extension.js",
        "contributes": { "themes": [
            { "label": "Owl: Night/Dark", "uiTheme": "vs-dark", "path": "./themes/night.json" }
        ] }
    }"#;
    const THEME: &str = r##"{ // comment
        "colors": { "editor.background": "#f0f0f0", "focusBorder": "#123456" }, }"##;

    #[test]
    fn installs_themes_from_a_folder_and_from_a_vsix() {
        let extension = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(extension.path().join("themes")).unwrap();
        std::fs::write(extension.path().join("package.json"), PACKAGE).unwrap();
        std::fs::write(extension.path().join("themes/night.json"), THEME).unwrap();
        std::fs::write(extension.path().join("extension.js"), "throw 1").unwrap();

        let vsix = extension.path().join("owl.vsix");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&vsix).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("extension/package.json", PACKAGE),
            ("extension/themes/night.json", THEME),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();

        for source in [extension.path(), vsix.as_path()] {
            let home = tempfile::TempDir::new().unwrap();
            let names = install(source, home.path()).unwrap();
            assert_eq!(names, ["Owl: Night/Dark"]);
            // The label is usable as the configured name; the stated kind wins over the
            // light background.
            let (themes, notice) = Themes::load(home.path(), Some("Owl: Night/Dark"));
            assert_eq!(notice, None);
            let theme = themes.active(false);
            assert!(theme.dark);
            assert_eq!(theme.accent, egui::Color32::from_rgb(0x12, 0x34, 0x56));
            let files: Vec<_> = std::fs::read_dir(home.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            assert_eq!(files, ["Owl- Night-Dark.json"], "only the theme is copied");
        }
    }

    #[test]
    fn refuses_extensions_without_themes_and_paths_that_escape() {
        let extension = tempfile::TempDir::new().unwrap();
        let home = tempfile::TempDir::new().unwrap();
        std::fs::write(
            extension.path().join("package.json"),
            r#"{ "contributes": {} }"#,
        )
        .unwrap();
        let err = install(extension.path(), home.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("no color themes"), "{err}");

        let escaping = PACKAGE.replace("./themes/night.json", "../outside.json");
        std::fs::write(extension.path().join("package.json"), escaping).unwrap();
        let err = install(extension.path(), home.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("outside the extension"), "{err}");
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }
}
