//! `--install`: takes the themes out of a VS Code extension folder or `.vsix` archive.

use std::path::Path;

use anyhow::{Context as _, Result};
use tiny_core::vsix::{extract_vsix_themes, sanitized_theme_filename};

use super::from_vscode;

/// Copies the color themes of the extension at `source` into `themes_dir`.
pub fn install(source: &Path, themes_dir: &Path) -> Result<Vec<String>> {
    let extracted = extract_vsix_themes(source)?;
    std::fs::create_dir_all(themes_dir)
        .with_context(|| format!("could not create {}", themes_dir.display()))?;
    let mut installed = Vec::new();
    for entry in extracted {
        let theme = from_vscode(&entry.raw_json, &entry.label)
            .with_context(|| format!("{} is not a color theme this app can read", entry.path))?;
        let mut json: serde_json::Value =
            serde_json::from_str(&tiny_core::config::strip_jsonc(&entry.raw_json))?;
        if let Some(object) = json.as_object_mut() {
            object.insert("name".to_owned(), entry.label.clone().into());
            let dark = match entry.ui_theme.as_deref() {
                Some(kind) => kind.contains("dark") || kind.contains("black"),
                None => theme.dark,
            };
            object
                .entry("type")
                .or_insert_with(|| if dark { "dark" } else { "light" }.into());
        }
        let target = themes_dir.join(format!("{}.json", sanitized_theme_filename(&entry.label)));
        std::fs::write(&target, serde_json::to_string_pretty(&json)?)
            .with_context(|| format!("could not write {}", target.display()))?;
        installed.push(entry.label);
    }
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::super::Themes;
    use super::*;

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
        tiny_core::vsix::write_test_vsix(
            &vsix,
            &[
                ("extension/package.json", PACKAGE),
                ("extension/themes/night.json", THEME),
            ],
        )
        .unwrap();

        for source in [extension.path(), vsix.as_path()] {
            let home = tempfile::TempDir::new().unwrap();
            let names = install(source, home.path()).unwrap();
            assert_eq!(names, ["Owl: Night/Dark"]);
            let (themes, notice) = Themes::load(home.path(), Some("Owl: Night/Dark"));
            assert_eq!(notice, None);
            let theme = themes.active(false);
            assert!(theme.dark);
            assert_eq!(
                [theme.accent.r(), theme.accent.g(), theme.accent.b()],
                [0x12, 0x34, 0x56]
            );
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
