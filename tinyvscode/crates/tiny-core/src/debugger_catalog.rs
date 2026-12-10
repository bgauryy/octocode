//! User-added debugger recipes. Registration stores data; only install executes a recipe.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tiny_lsp::catalog::{Catalog, ServerEntry};

use tiny_lsp::dap::packages::valid_name;
fn path(home: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        valid_name(name),
        "Debugger name must contain letters, numbers or hyphens"
    );
    Ok(home.join("debuggers/catalog").join(format!("{name}.json")))
}
pub fn load(home: &Path, name: &str) -> Result<ServerEntry> {
    if name == "codelldb" {
        return tiny_lsp::dap::packages::codelldb();
    }
    let raw = std::fs::read(path(home, name)?).context("Unknown debugger; add its recipe first")?;
    validated(&raw)
}
fn validated(bytes: &[u8]) -> Result<ServerEntry> {
    let raw: Value = serde_json::from_slice(bytes)?;
    let entry: ServerEntry = serde_json::from_value(raw.clone())?;
    ensure!(
        valid_name(&entry.name) && entry.name != "javascript",
        "Invalid or reserved debugger name"
    );
    ensure!(
        !entry.install.is_empty(),
        "Debugger package needs an install recipe"
    );
    let languages: Vec<_> = entry
        .languages
        .iter()
        .map(|key| json!({"name":key,"extensions":[key]}))
        .collect();
    Catalog::parse(&toml::to_string(
        &json!({"language":languages,"server":[raw]}),
    )?)?;
    Ok(entry)
}
pub fn add(home: &Path, file: &Path) -> Result<String> {
    let bytes = std::fs::read(file).context("Reading debugger recipe")?;
    let entry = validated(&bytes)?;
    ensure!(
        entry.name != "codelldb",
        "CodeLLDB uses the built-in pinned recipe"
    );
    let dest = path(home, &entry.name)?;
    std::fs::create_dir_all(dest.parent().context("catalog directory")?)?;
    let stage = dest.with_extension(format!("{}.partial", std::process::id()));
    std::fs::write(&stage, bytes)?;
    std::fs::rename(stage, dest)?;
    Ok(entry.name)
}
pub fn names(home: &Path) -> Vec<String> {
    std::fs::read_dir(home.join("debuggers/catalog"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            (path.extension().is_some_and(|e| e == "json"))
                .then(|| path.file_stem()?.to_str().map(str::to_owned))
                .flatten()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_rejects_path_escape_and_unpinned_malformed_archives() {
        assert!(!valid_name("../escape"));
        assert!(validated(br#"{"name":"javascript","languages":["js"],"command":"node","runtime":"node","install":[]}"#).is_err());
        let bad = br#"{"name":"debug-example","languages":["rs"],"command":"adapter","runtime":"none","install":[{"kind":"release","repo":"owner/repo","tag":"../../escape","asset":[]}]}"#;
        assert!(validated(bad).is_err());
    }
}
