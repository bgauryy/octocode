//! Finding one catalog server: the configured command, the server home, the search path,
//! toolchain detections, and a trusted project's own `node_modules/.bin`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::catalog::{Recipe, ServerEntry, platform_id};
use crate::process::{is_executable, join_paths, run_bounded, which};

/// A default bound for one toolchain detection; the caller may set its own.
pub const DETECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Where a server was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The user's `[lsp]` command.
    Configured,
    /// Installed by the editor under the servers directory.
    ServerHome,
    /// On the search path.
    Path,
    /// Reported by a toolchain (`rustup which`, `xcrun --find`).
    Toolchain,
    /// The project's `node_modules/.bin` (trusted folders only).
    Project,
}

/// A server that can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub args: Vec<String>,
    /// Environment the server needs (a gem install's `GEM_PATH`).
    pub env: Vec<(String, String)>,
    pub how: How,
}

impl Found {
    /// The launch line for [`crate::Server::start`]: the program and its arguments, behind
    /// `env NAME=value` when the server needs environment, each quoted when it needs it
    /// ([`crate::join_command`]), so a path with a space survives.
    pub fn command_line(&self) -> String {
        command_line(&self.path, &self.args, &self.env)
    }
}

pub(crate) fn command_line(path: &Path, args: &[String], env: &[(String, String)]) -> String {
    let mut words: Vec<String> = Vec::new();
    if !env.is_empty() {
        words.push("env".to_owned());
        words.extend(env.iter().map(|(name, value)| format!("{name}={value}")));
    }
    words.push(path.to_string_lossy().into_owned());
    words.extend(args.iter().cloned());
    crate::join_command(&words)
}

/// What [`find_server`] needs to know. Nothing is read from the process environment, so tests
/// and windows with different folders do not interfere.
#[derive(Debug, Clone)]
pub struct FindContext {
    /// The `[lsp]` command for the file key being resolved, when the user set one.
    pub configured: Option<String>,
    /// `~/.tinyeditor/servers` ([`crate::catalog::servers_dir`]).
    pub servers_dir: PathBuf,
    /// Where programs are looked up: see [`search_path`].
    pub search_path: OsString,
    /// The open folder.
    pub project: Option<PathBuf>,
    /// Whether the user trusts the open folder; only then is its `node_modules/.bin` used.
    pub trusted: bool,
    /// The bound of one toolchain detection.
    pub detect_timeout: Duration,
    /// [`platform_id`] unless a test says otherwise.
    pub platform: String,
}

impl FindContext {
    pub fn new(servers_dir: PathBuf, search_path: OsString) -> Self {
        Self {
            configured: None,
            servers_dir,
            search_path,
            project: None,
            trusted: false,
            detect_timeout: DETECT_TIMEOUT,
            platform: platform_id(),
        }
    }

    /// A working folder that holds no project configuration, for toolchain detections.
    fn neutral_dir(&self) -> PathBuf {
        self.servers_dir
            .ancestors()
            .find(|dir| dir.is_dir())
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    }
}

/// Parses a version-bearing folder name (`v22.23.2`, `3.13`) into numeric components so
/// `v26.13.0` sorts ahead of `v9.0.0` instead of lexicographically behind it.
fn version_key(name: &OsStr) -> (u32, u32, u32) {
    let raw = name.to_string_lossy();
    let trimmed = raw.trim_start_matches(['v', 'V']);
    let mut parts = trimmed.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn versioned_bin_dirs(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut found: Vec<((u32, u32, u32), PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let bin = entry.path().join("bin");
            bin.is_dir().then(|| (version_key(&entry.file_name()), bin))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    found.into_iter().map(|(_, bin)| bin).collect()
}

/// The folders where the usual installers put programs, which a window started from the Dock
/// or a desktop launcher often lacks on its `PATH`: `~/.local/bin` (uv, pip --user),
/// Node version managers (`nvm`, `volta`, `fnm`, `asdf`, `mise`, `bun`, `pnpm`),
/// Python installers (`~/Library/Python/*/bin`, `/Library/Frameworks/Python.framework`, Conda),
/// `~/.cargo/bin`, `~/go/bin`, `~/.dotnet/tools`, `~/.ghcup/bin`, Coursier, and Homebrew
/// (including keg-only `llvm/bin` for `clangd`).
pub fn user_tool_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join(".volta/bin"),
        home.join(".bun/bin"),
        home.join("Library/pnpm"),
        home.join(".local/share/pnpm"),
        home.join(".fnm/current/bin"),
        home.join(".local/share/mise/shims"),
        home.join(".asdf/shims"),
    ];
    dirs.extend(versioned_bin_dirs(&home.join(".nvm/versions/node")));
    dirs.extend(versioned_bin_dirs(&home.join("Library/Python")));
    dirs.extend(versioned_bin_dirs(Path::new(
        "/Library/Frameworks/Python.framework/Versions",
    )));
    dirs.extend([
        home.join(".cargo/bin"),
        home.join("go/bin"),
        home.join(".dotnet/tools"),
        home.join(".ghcup/bin"),
        home.join("Library/Application Support/Coursier/bin"),
        home.join(".local/share/coursier/bin"),
        home.join("miniforge3/bin"),
        home.join("miniconda3/bin"),
        home.join("anaconda3/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/opt/homebrew/opt/llvm/bin"),
        PathBuf::from("/opt/homebrew/anaconda3/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/local/opt/llvm/bin"),
        PathBuf::from("/home/linuxbrew/.linuxbrew/bin"),
    ]);
    dirs
}

/// `path_var` (the process's `PATH`) followed by [`user_tool_dirs`] of `home`, without repeats.
pub fn search_path(path_var: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let from_path = path_var
        .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .unwrap_or_default();
    let extra = home.map(user_tool_dirs).unwrap_or_default();
    join_paths(from_path.into_iter().chain(extra))
}

/// Effective `PATH` for spawning a language server, augmented with [`user_tool_dirs`] so
/// scripts starting with `#!/usr/bin/env node` or `python3` work when launched from the Dock.
pub(crate) fn runtime_search_path() -> OsString {
    search_path(
        std::env::var_os("PATH").as_deref(),
        std::env::home_dir().as_deref(),
    )
}

/// Resolves a bare command name against `search_path` (skipping rustup's proxy only when
/// unneeded); paths containing a directory separator are returned as-is.
pub(crate) fn resolve_launch_program(program: &str, search_path: &OsStr) -> PathBuf {
    let as_path = Path::new(program);
    if as_path.components().count() > 1 {
        return as_path.to_path_buf();
    }
    which(program, search_path).unwrap_or_else(|| as_path.to_path_buf())
}

/// Looks for a catalog server; see the module documentation for the order.
pub fn find_server(entry: &ServerEntry, ctx: &FindContext) -> Option<Found> {
    if let Some(line) = &ctx.configured {
        let words = crate::split_command(line).ok()?;
        let (program, args) = words.split_first()?;
        let path = which(program, &ctx.search_path)?;
        return Some(Found {
            path,
            args: args.to_vec(),
            env: Vec::new(),
            how: How::Configured,
        });
    }
    let program = entry.program();
    let found = |path: PathBuf, env: Vec<(String, String)>, how: How| Found {
        path,
        args: entry.args(),
        env,
        how,
    };

    let home = entry.home_in(&ctx.servers_dir);
    for recipe in entry
        .install
        .iter()
        .filter(|recipe| recipe.applies_on(&ctx.platform))
    {
        let Some(path) = recipe.installed_program(program, &home, &ctx.platform) else {
            continue;
        };
        let complete = match recipe {
            Recipe::Release(release) => home
                .join(&release.tag)
                .join(crate::install::MARKER)
                .is_file(),
            _ => true,
        };
        if complete && is_executable(&path) {
            return Some(found(path, recipe.launch_env(&home), How::ServerHome));
        }
    }

    if let Some(path) = which(program, &ctx.search_path).filter(|path| !is_rustup_proxy(path)) {
        return Some(found(path, Vec::new(), How::Path));
    }

    for recipe in entry
        .install
        .iter()
        .filter(|recipe| recipe.applies_on(&ctx.platform))
    {
        let Recipe::Bundled { detect, .. } = recipe else {
            continue;
        };
        let Some((tool, args)) = detect.split_first() else {
            continue;
        };
        let Some(tool) = which(tool, &ctx.search_path) else {
            continue;
        };
        let Some(output) = run_bounded(&tool, args, &ctx.neutral_dir(), ctx.detect_timeout) else {
            continue;
        };
        let path = PathBuf::from(output.lines().next().unwrap_or_default().trim());
        if path.is_absolute() && is_executable(&path) {
            return Some(found(path, Vec::new(), How::Toolchain));
        }
    }

    if ctx.trusted
        && let Some(project) = &ctx.project
    {
        let path = project.join("node_modules").join(".bin").join(program);
        if is_executable(&path) {
            return Some(found(path, Vec::new(), How::Project));
        }
    }
    None
}

/// A program on `PATH` that is rustup's proxy (`~/.cargo/bin/rust-analyzer` links to `rustup`)
/// is not the server: the proxy fails when the component is not installed, and it follows the
/// working folder's toolchain. The toolchain detection asks rustup instead.
fn is_rustup_proxy(path: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|real| {
        real.file_stem()
            .is_some_and(|stem| stem.to_string_lossy().starts_with("rustup"))
    })
}
