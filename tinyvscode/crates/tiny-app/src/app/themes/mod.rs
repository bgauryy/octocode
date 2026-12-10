//! Theme file loading, bundled palettes, VS Code `.vsix` theme installation, and the active
//! [`Themes`] selection. Pure color math and [`Theme`] rendering live in `tiny_ui::theme`.

mod catalog;
pub(crate) mod install;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod example_tests;
mod toml_file;
mod vscode;

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use tiny_ui::theme::Theme;

pub use catalog::Themes;
pub use toml_file::from_toml;
pub use vscode::from_vscode;

/// The picker's entry that forgets the picked theme.
pub const FOLLOW_SETTINGS: &str = "Follow the settings file";

/// The largest theme file read.
const MAX_THEME_BYTES: u64 = 4 << 20;

/// Reads a theme file (`.toml`, `.json`, or `.jsonc`) from disk.
pub fn load_theme(path: &Path) -> Result<Theme> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("could not read {}", path.display()))?
        .len();
    if size > MAX_THEME_BYTES {
        bail!("{} is too large for a theme", path.display());
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("could not read {}", path.display()))?;
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let theme = match path.extension().and_then(|ext| ext.to_str()) {
        Some("toml") => from_toml(&text, &stem),
        Some("json" | "jsonc") => from_vscode(&text, &stem),
        _ => bail!("{} is neither .toml nor .json", path.display()),
    };
    theme.with_context(|| format!("{} is not a theme", path.display()))
}
