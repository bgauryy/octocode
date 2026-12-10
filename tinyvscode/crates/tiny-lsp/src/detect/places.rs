//! Where installers put programs, per operating system: the folders a window started from the
//! Dock, a desktop launcher or the Start menu often lacks on its `PATH`.
//!
//! Each list is for one OS only. A folder of another OS is never probed: on macOS `/home` is an
//! automount, and a stat under `/home/linuxbrew` costs ~14 ms (measured 2026-12-10), so one full
//! catalog scan once spent about half a second on a Linux-only folder.
//!
//! Order: folders the user named through an environment variable (`CARGO_HOME`, `GOBIN`, …)
//! first, then per-user installers and version managers, then system package managers.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Reads one environment variable; empty values count as unset.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The tool folders for this machine's OS and `home`, honoring the process environment.
pub fn user_tool_dirs(home: &Path) -> Vec<PathBuf> {
    tool_dirs(std::env::consts::OS, home, &|name| {
        std::env::var_os(name).filter(|value| !value.is_empty())
    })
}

/// The tool folders for `os` (a `std::env::consts::OS` value), `home` and `env`. Pure apart
/// from listing the version folders of `nvm` and Python, so tests pass their own `env`.
pub(crate) fn tool_dirs(os: &str, home: &Path, env: Env<'_>) -> Vec<PathBuf> {
    let mut dirs = env_dirs(os, home, env);
    match os {
        "windows" => dirs.extend(windows_dirs(home, env)),
        "macos" => {
            dirs.extend(unix_user_dirs(home, env));
            dirs.extend(macos_dirs(home));
        }
        _ => {
            dirs.extend(unix_user_dirs(home, env));
            dirs.extend(linux_dirs(home, env));
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

fn var(env: Env<'_>, name: &str) -> Option<PathBuf> {
    env(name).map(PathBuf::from)
}

/// Folders the user chose through a tool's own environment variable.
fn env_dirs(os: &str, home: &Path, env: Env<'_>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let bin = |name: &str| var(env, name).map(|dir| dir.join("bin"));
    dirs.extend(var(env, "GOBIN"));
    if let Some(gopath) = env("GOPATH") {
        dirs.extend(std::env::split_paths(&gopath).map(|dir| dir.join("bin")));
    }
    dirs.extend(bin("CARGO_HOME"));
    if let Some(pnpm) = var(env, "PNPM_HOME") {
        // pnpm 9+ links global bins into `$PNPM_HOME/bin`; older releases into `$PNPM_HOME`.
        dirs.push(pnpm.join("bin"));
        dirs.push(pnpm);
    }
    dirs.extend(bin("VOLTA_HOME"));
    dirs.extend(bin("BUN_INSTALL"));
    dirs.extend(bin("DENO_INSTALL"));
    dirs.extend(bin("OPAM_SWITCH_PREFIX"));
    dirs.extend(bin("JULIAUP_HOME"));
    if let Some(nvm) = var(env, "NVM_DIR") {
        dirs.extend(versioned_bin_dirs(&nvm.join("versions/node")));
    }
    if os != "windows" {
        dirs.extend(var(env, "XDG_BIN_HOME"));
        let data = var(env, "XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        dirs.push(data.join("mise/shims"));
        dirs.push(data.join("nvim/mason/bin"));
    }
    dirs
}

/// Per-user installers shared by macOS and Linux.
fn unix_user_dirs(home: &Path, env: Env<'_>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        ".local/bin",
        ".cargo/bin",
        "go/bin",
        ".volta/bin",
        ".bun/bin",
        ".deno/bin",
        ".fnm/current/bin",
        ".npm-global/bin",
        ".asdf/shims",
        ".rbenv/shims",
        ".pyenv/shims",
        ".dotnet/tools",
        ".ghcup/bin",
        ".opam/default/bin",
        ".juliaup/bin",
        ".elan/bin",
        ".nimble/bin",
        ".nix-profile/bin",
        "miniforge3/bin",
        "miniconda3/bin",
        "anaconda3/bin",
    ]
    .iter()
    .map(|rel| home.join(rel))
    .collect();
    if env("NVM_DIR").is_none() {
        dirs.extend(versioned_bin_dirs(&home.join(".nvm/versions/node")));
    }
    dirs
}

fn macos_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![home.join("Library/pnpm/bin"), home.join("Library/pnpm")];
    dirs.extend(versioned_bin_dirs(&home.join("Library/Python")));
    dirs.extend(versioned_bin_dirs(Path::new(
        "/Library/Frameworks/Python.framework/Versions",
    )));
    dirs.push(home.join("Library/Application Support/Coursier/bin"));
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/opt/homebrew/opt/llvm/bin",
            "/opt/homebrew/anaconda3/bin",
            "/usr/local/bin",
            "/usr/local/opt/llvm/bin",
            "/opt/local/bin",
            "/nix/var/nix/profiles/default/bin",
            "/run/current-system/sw/bin",
            // Shipped with the Command Line Tools (clangd, sourcekit-lsp): a stat here costs
            // nothing and, unlike `xcrun`, never asks to install the tools when they are absent.
            "/Library/Developer/CommandLineTools/usr/bin",
        ]
        .map(PathBuf::from),
    );
    dirs
}

fn linux_dirs(home: &Path, env: Env<'_>) -> Vec<PathBuf> {
    let data = var(env, "XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let mut dirs = vec![
        data.join("pnpm/bin"),
        data.join("pnpm"),
        data.join("coursier/bin"),
        home.join(".linuxbrew/bin"),
    ];
    if let Some(user) = env("USER") {
        dirs.push(Path::new("/etc/profiles/per-user").join(user).join("bin"));
    }
    dirs.extend(
        [
            "/home/linuxbrew/.linuxbrew/bin",
            "/usr/local/bin",
            "/snap/bin",
            "/nix/var/nix/profiles/default/bin",
            "/run/current-system/sw/bin",
        ]
        .map(PathBuf::from),
    );
    dirs
}

fn windows_dirs(home: &Path, env: Env<'_>) -> Vec<PathBuf> {
    let roaming = var(env, "APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"));
    let local = var(env, "LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local"));
    let program_data = var(env, "ProgramData").unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let program_files =
        var(env, "ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let scoop = var(env, "SCOOP").unwrap_or_else(|| home.join("scoop"));
    let chocolatey =
        var(env, "ChocolateyInstall").unwrap_or_else(|| program_data.join("chocolatey"));
    let mut dirs = vec![
        roaming.join("npm"),
        local.join("pnpm/bin"),
        local.join("pnpm"),
        local.join("Volta/bin"),
        home.join(".cargo/bin"),
        home.join("go/bin"),
        home.join(".bun/bin"),
        home.join(".deno/bin"),
        home.join(".dotnet/tools"),
        local.join("Microsoft/WinGet/Links"),
        program_files.join("WinGet/Links"),
        local.join("mise/shims"),
        scoop.join("shims"),
        chocolatey.join("bin"),
        local.join("nvim-data/mason/bin"),
        roaming.join("Coursier/data/bin"),
        PathBuf::from(r"C:\ghcup\bin"),
        program_files.join("LLVM/bin"),
    ];
    for parent in [local.join("Programs/Python"), roaming.join("Python")] {
        dirs.extend(
            versioned_dirs(&parent)
                .into_iter()
                .map(|dir| dir.join("Scripts")),
        );
    }
    dirs
}

/// Parses a version-bearing folder name (`v22.23.2`, `Python313`, `3.13`) into numeric
/// components so `v26.13.0` sorts ahead of `v9.0.0` instead of lexicographically behind it.
fn version_key(name: &str) -> (u32, u32, u32) {
    let digits: String = name
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .to_owned();
    let mut parts = digits.split('.').map(|s| {
        s.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// The version folders of `parent`, newest first.
fn versioned_dirs(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut found: Vec<((u32, u32, u32), PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| {
            (
                version_key(&entry.file_name().to_string_lossy()),
                entry.path(),
            )
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    found.into_iter().map(|(_, dir)| dir).collect()
}

fn versioned_bin_dirs(parent: &Path) -> Vec<PathBuf> {
    versioned_dirs(parent)
        .into_iter()
        .map(|dir| dir.join("bin"))
        .filter(|bin| bin.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn nvm_versions_sort_semantically_newest_first() {
        let temp = tempfile::TempDir::new().unwrap();
        let home = temp.path();
        for ver in ["v9.11.2", "v22.23.2", "v20.20.0", "v26.13.0"] {
            std::fs::create_dir_all(home.join(".nvm/versions/node").join(ver).join("bin")).unwrap();
        }
        let nvm: Vec<String> = tool_dirs("macos", home, &no_env)
            .iter()
            .filter(|p| p.to_string_lossy().contains(".nvm/versions/node"))
            .filter_map(|p| Some(p.parent()?.file_name()?.to_str()?.to_owned()))
            .collect();
        assert_eq!(nvm, ["v26.13.0", "v22.23.2", "v20.20.0", "v9.11.2"]);
    }

    #[test]
    fn each_os_probes_only_its_own_folders() {
        let home = Path::new("/h");
        let mac = tool_dirs("macos", home, &no_env);
        let linux = tool_dirs("linux", home, &no_env);
        let windows = tool_dirs("windows", Path::new(r"C:\Users\u"), &no_env);
        let has = |dirs: &[PathBuf], needle: &str| {
            dirs.iter().any(|d| d.to_string_lossy().contains(needle))
        };
        assert!(!has(&mac, "/home/linuxbrew"), "macOS automounts /home");
        assert!(has(&linux, "/home/linuxbrew/.linuxbrew/bin"));
        assert!(!has(&linux, "/opt/homebrew") && !has(&linux, "Library/"));
        assert!(has(&mac, "/opt/homebrew/bin"));
        assert!(has(&windows, "WinGet") && has(&windows, "npm") && has(&windows, "scoop"));
        assert!(!has(&windows, "/usr/local/bin"));
    }

    #[test]
    fn environment_folders_come_first_and_repeat_nothing() {
        let env = |name: &str| match name {
            "CARGO_HOME" => Some(OsString::from("/opt/cargo")),
            "GOBIN" => Some(OsString::from("/h/go/bin")),
            "XDG_DATA_HOME" => Some(OsString::from("/data")),
            _ => None,
        };
        let dirs = tool_dirs("linux", Path::new("/h"), &env);
        assert_eq!(dirs[0], Path::new("/h/go/bin"));
        assert_eq!(dirs[1], Path::new("/opt/cargo/bin"));
        assert!(dirs.contains(&PathBuf::from("/data/nvim/mason/bin")));
        assert!(dirs.contains(&PathBuf::from("/data/pnpm")));
        let unique: std::collections::HashSet<_> = dirs.iter().collect();
        assert_eq!(unique.len(), dirs.len(), "no folder twice");
    }

    #[test]
    fn version_keys_read_digits_after_a_prefix() {
        assert!(version_key("v26.13.0") > version_key("v9.0.0"));
        assert!(version_key("Python313") > version_key("Python39"));
        assert_eq!(version_key("3.13"), (3, 13, 0));
    }
}
