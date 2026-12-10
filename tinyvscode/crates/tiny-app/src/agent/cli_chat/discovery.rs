//! Where the CLI lookup (`CliChat::discover`) looks for coding-agent CLIs: `PATH`, then the
//! folders installers put them in when a GUI app's `PATH` lacks them. Reads only the
//! environment and `~/.npmrc`; it never runs `npm`.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folders to search, in order. `var` reads one environment variable.
pub(super) fn search_dirs(var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = var("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let home = var("HOME").map(PathBuf::from);
    if let Some(home) = &home {
        dirs.extend([home.join(".local/bin"), home.join(".cargo/bin")]);
    }
    dirs.extend(npm_global_bins(&var, home.as_deref()));
    dirs.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

/// Where `npm i -g` puts executables: the prefix from `NPM_CONFIG_PREFIX` or `~/.npmrc`,
/// the common `~/.npm-global`, and npm's Windows default under `%APPDATA%`.
fn npm_global_bins(var: &impl Fn(&str) -> Option<OsString>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut prefixes: Vec<PathBuf> = ["NPM_CONFIG_PREFIX", "npm_config_prefix"]
        .into_iter()
        .filter_map(|name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from))
        .collect();
    if let Some(home) = home {
        let npmrc = std::fs::read_to_string(home.join(".npmrc")).unwrap_or_default();
        prefixes.extend(npmrc_prefix(&npmrc, home));
        prefixes.push(home.join(".npm-global"));
    }
    let mut bins: Vec<PathBuf> = prefixes.into_iter().map(bin_of).collect();
    if cfg!(windows)
        && let Some(appdata) = var("APPDATA")
    {
        bins.push(PathBuf::from(appdata).join("npm"));
    }
    bins
}

/// npm puts global executables in `<prefix>/bin`, or the prefix itself on Windows.
fn bin_of(prefix: PathBuf) -> PathBuf {
    if cfg!(windows) {
        prefix
    } else {
        prefix.join("bin")
    }
}

/// The `prefix=` line of an `.npmrc`, with a leading `~` meaning `home`.
fn npmrc_prefix(npmrc: &str, home: &Path) -> Option<PathBuf> {
    npmrc.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        if key.trim() != "prefix" {
            return None;
        }
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            return None;
        }
        Some(match value.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(value),
        })
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// npm's global folder is searched from the variable, `~/.npmrc` and `~/.npm-global`,
    /// after `PATH` and without duplicates.
    #[test]
    fn npm_global_bins_are_searched() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join(".npmrc"),
            "color=false\nprefix = ~/npm-root\n",
        )
        .unwrap();
        let home_dir = home.path().as_os_str().to_owned();
        let var = |name: &str| match name {
            "HOME" => Some(home_dir.clone()),
            "PATH" => Some(OsString::from("/usr/bin:/opt/homebrew/bin")),
            "NPM_CONFIG_PREFIX" => Some(OsString::from("/opt/npm")),
            _ => None,
        };
        let dirs = search_dirs(var);
        let at = |dir: PathBuf| dirs.iter().position(|d| *d == dir);
        assert_eq!(at("/usr/bin".into()), Some(0), "PATH first");
        for dir in [
            PathBuf::from("/opt/npm/bin"),
            home.path().join("npm-root/bin"),
            home.path().join(".npm-global/bin"),
        ] {
            assert!(
                at(dir.clone()).is_some_and(|i| i > 1),
                "{dir:?} in {dirs:?}"
            );
        }
        let brew = dirs.iter().filter(|d| d.ends_with("homebrew/bin")).count();
        assert_eq!(brew, 1, "searched once: {dirs:?}");
    }
}
