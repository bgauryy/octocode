//! rustup's own files, read instead of running `rustup`: the default toolchain's components.

use std::path::{Path, PathBuf};

use super::find::FindContext;
use crate::catalog::{Recipe, ServerEntry};
use crate::process::is_executable;

/// A rustup component of the default toolchain, read from rustup's own files: what
/// `rustup which <program>` answers in a neutral folder, by two `stat`s and no subprocess.
/// The first run of `rustup` from a just-launched app can take longer than the detection bound
/// (seen on a Dock launch, 2026-12-10), which made an installed rust-analyzer look missing.
pub(super) fn rustup_default_component(
    entry: &ServerEntry,
    program: &str,
    ctx: &FindContext,
) -> Option<PathBuf> {
    let rustup = entry
        .install
        .iter()
        .any(|recipe| matches!(recipe, Recipe::Rustup { .. }));
    rustup_component_in(ctx.rustup_home.as_deref().filter(|_| rustup)?, program)
}

/// rustup's home from the process environment: `RUSTUP_HOME`, else `~/.rustup`.
pub fn rustup_home() -> Option<PathBuf> {
    std::env::var_os("RUSTUP_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".rustup")))
}

fn rustup_component_in(rustup_home: &Path, program: &str) -> Option<PathBuf> {
    let settings = std::fs::read_to_string(rustup_home.join("settings.toml")).ok()?;
    let table: toml::Table = toml::from_str(&settings).ok()?;
    let default = table.get("default_toolchain")?.as_str()?;
    let toolchains = rustup_home.join("toolchains");
    // `stable` names the folder `stable-<host triple>`; a full name is the folder itself.
    let folder = if toolchains.join(default).is_dir() {
        toolchains.join(default)
    } else {
        let prefix = format!("{default}-");
        std::fs::read_dir(&toolchains)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
            })?
    };
    let exe = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_owned()
    };
    let path = folder.join("bin").join(exe);
    is_executable(&path).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::rustup_component_in;

    #[test]
    fn the_default_toolchain_component_is_found_without_running_rustup() {
        let temp = tempfile::TempDir::new().unwrap();
        let home = temp.path();
        let bin = home.join("toolchains/stable-aarch64-apple-darwin/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join(if cfg!(windows) {
            "rust-analyzer.exe"
        } else {
            "rust-analyzer"
        });
        std::fs::write(&exe, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let settings = |default: &str| {
            std::fs::write(
                home.join("settings.toml"),
                format!("version = \"12\"\ndefault_toolchain = \"{default}\"\n"),
            )
            .unwrap();
        };
        settings("stable-aarch64-apple-darwin");
        assert_eq!(
            rustup_component_in(home, "rust-analyzer"),
            Some(exe.clone())
        );
        settings("stable");
        assert_eq!(
            rustup_component_in(home, "rust-analyzer"),
            Some(exe.clone())
        );
        settings("nightly");
        assert_eq!(
            rustup_component_in(home, "rust-analyzer"),
            None,
            "component not in that toolchain"
        );
        assert_eq!(rustup_component_in(home, "clippy-driver"), None);
    }
}
