//! Optional native debugger packages reuse the verified release installer.
use crate::catalog::{Recipe, ServerEntry};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
pub fn installed(name: &str) -> Result<crate::install::InstalledCommand> {
    anyhow::ensure!(valid_name(name), "Invalid debugger package name");
    let path = home()?.join("debuggers").join(name).join("command.json");
    let bytes =
        std::fs::read(path).context("Debugger is not installed; use --debuggers install NAME")?;
    serde_json::from_slice(&bytes).context("Invalid installed debugger command")
}

pub fn codelldb() -> Result<ServerEntry> {
    serde_json::from_str(include_str!("../../assets/codelldb.json"))
        .context("Invalid bundled CodeLLDB package catalog")
}
pub fn home() -> Result<PathBuf> {
    std::env::var_os("TINYEDITOR_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".tinyeditor")))
        .context("Cannot locate debugger home")
}
pub fn codelldb_command(home: &Path) -> Result<PathBuf> {
    let entry = codelldb()?;
    let Some(Recipe::Release(release)) = entry.install.first() else {
        anyhow::bail!("CodeLLDB has no release recipe");
    };
    let platform = crate::catalog::platform_id();
    let asset = release
        .asset_for(&platform)
        .context("CodeLLDB package is unavailable for this platform")?;
    Ok(home
        .join("debuggers/codelldb")
        .join(&release.tag)
        .join(&asset.bin))
}
pub const fn rust_command() -> &'static str {
    if cfg!(target_os = "macos") {
        "xcrun lldb-dap"
    } else {
        "lldb-dap"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_packages_are_pinned_and_contained() {
        let entry = codelldb().unwrap();
        let Recipe::Release(release) = &entry.install[0] else {
            panic!("release");
        };
        for asset in &release.assets {
            assert_eq!(asset.sha256.len(), 64);
            assert!(asset.size > 0);
            assert!(asset.bin.starts_with("extension/adapter/"));
            assert!(!Path::new(&asset.bin).is_absolute());
        }
    }
}
