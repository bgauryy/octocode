//! Confined VS Code extension folder and `.vsix` (zip) color-theme reader (`tinyeditor --install`).

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};

const MAX_FILE_BYTES: u64 = 4 << 20;

/// One `contributes.themes` entry extracted from an extension folder or `.vsix` archive.
#[derive(Debug, Clone)]
pub struct ExtractedTheme {
    pub path: String,
    pub label: String,
    pub ui_theme: Option<String>,
    pub raw_json: String,
}

enum Source {
    Folder(PathBuf),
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
                entry
                    .take(MAX_FILE_BYTES)
                    .read_to_string(&mut text)
                    .with_context(|| format!("could not read {relative}"))?;
            }
        }
        Ok(text)
    }
}

/// Sanitized theme output filename stem (`letters`, `digits`, `-`, `_`, `.`, and spaces).
pub fn sanitized_theme_filename(label: &str) -> String {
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

/// Reads `package.json` and every `contributes.themes` JSON file from a folder or `.vsix` archive.
pub fn extract_vsix_themes(source: &Path) -> Result<Vec<ExtractedTheme>> {
    let mut extension = Source::open(source)?;
    let package: serde_json::Value = serde_json::from_str(&extension.read("package.json")?)
        .context("the extension's package.json is not JSON")?;
    let listed = package
        .pointer("/contributes/themes")
        .and_then(serde_json::Value::as_array)
        .filter(|themes| !themes.is_empty())
        .context("the extension contributes no color themes; only themes can be installed")?;

    let mut out = Vec::with_capacity(listed.len());
    for entry in listed {
        let path = entry
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("a theme entry has no path")?;
        let label = entry
            .get("label")
            .or_else(|| entry.get("id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("theme")
            .to_owned();
        let ui_theme = entry
            .get("uiTheme")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let raw_json = extension.read(path)?;
        out.push(ExtractedTheme {
            path: path.to_owned(),
            label,
            ui_theme,
            raw_json,
        });
    }
    Ok(out)
}

/// Writes an uncompressed/deflated `.vsix` zip archive containing `(entry_path, utf8_body)` pairs.
#[cfg(any(test, feature = "test-support"))]
pub fn write_test_vsix(vsix_path: &Path, entries: &[(&str, &str)]) -> Result<()> {
    use std::io::Write as _;
    let mut writer = zip::ZipWriter::new(std::fs::File::create(vsix_path)?);
    let options = zip::write::SimpleFileOptions::default();
    for &(name, body) in entries {
        writer.start_file(name, options)?;
        writer.write_all(body.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}
