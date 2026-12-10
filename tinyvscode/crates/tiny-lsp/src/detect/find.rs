//! Finding one catalog server: the configured command, the server home, the search path,
//! toolchain detections, a trusted project's own `node_modules/.bin`, and last the login
//! shell's `PATH`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::places::user_tool_dirs;
use super::{remembered, rustup::rustup_default_component, shell_path};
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
    /// On the login shell's `PATH` only (a window started outside a terminal).
    LoginShell,
}

impl How {
    /// Where the server came from, for the status bar and `--lsp-health`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Configured => "your [lsp] setting",
            Self::ServerHome => "installed by tinyeditor",
            Self::Path => "found on PATH",
            Self::Toolchain => "found by its toolchain",
            Self::Project => "the folder's node_modules",
            Self::LoginShell => "found on the login shell's PATH",
        }
    }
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
    /// Whether a server found nowhere else is looked up on the login shell's `PATH`
    /// ([`super::shell_path`]); off unless the caller asks, so tests never start a shell.
    pub login_shell: bool,
    /// rustup's home (`RUSTUP_HOME` or `~/.rustup`), for the default toolchain's components;
    /// `None` skips that lookup. Set by the caller, so tests never see this machine's rustup.
    pub rustup_home: Option<PathBuf>,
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
            login_shell: false,
            rustup_home: None,
        }
    }

    /// Where discovery keeps what it learned (`<servers>/.discovery`).
    pub(crate) fn discovery_dir(&self) -> PathBuf {
        self.servers_dir.join(".discovery")
    }

    /// A working folder that holds no project configuration, for toolchain detections.
    fn neutral_dir(&self) -> PathBuf {
        self.servers_dir
            .ancestors()
            .find(|dir| dir.is_dir())
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    }
}

/// `path_var` (the process's `PATH`) followed by [`user_tool_dirs`] of `home`, without repeats.
/// Relative entries (`.`, `bin`) are dropped: they would resolve inside the open folder, whose
/// programs run only when the folder is trusted (see [`How::Project`]).
pub fn search_path(path_var: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let from_path = path_var
        .map(|path| {
            std::env::split_paths(path)
                .filter(|dir| dir.is_absolute())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let extra = home.map(user_tool_dirs).unwrap_or_default();
    join_paths(from_path.into_iter().chain(extra))
}

/// Effective `PATH` for spawning a language server, augmented with [`user_tool_dirs`] so
/// scripts starting with `#!/usr/bin/env node` or `python3` work when launched from the Dock.
/// When a lookup already read the login shell's `PATH`, its folders follow, so a server found
/// there (a Node server under nvm) also finds its interpreter.
pub(crate) fn runtime_search_path() -> OsString {
    let base = search_path(
        std::env::var_os("PATH").as_deref(),
        std::env::home_dir().as_deref(),
    );
    match shell_path::already_read() {
        Some(shell) => join_paths(
            std::env::split_paths(&base)
                .chain(std::env::split_paths(&shell).filter(|dir| dir.is_absolute())),
        ),
        None => base,
    }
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

    let shim = |path: &PathBuf| is_rustup_proxy(path) || is_xcode_shim(path, entry);
    if let Some(path) = which(program, &ctx.search_path).filter(|path| !shim(path)) {
        return Some(found(path, Vec::new(), How::Path));
    }

    if let Some(path) =
        rustup_default_component(entry, program, ctx).or_else(|| toolchain_detection(entry, ctx))
    {
        return Some(found(path, Vec::new(), How::Toolchain));
    }

    if ctx.trusted
        && let Some(project) = &ctx.project
    {
        let path = project.join("node_modules").join(".bin").join(program);
        if is_executable(&path) {
            return Some(found(path, Vec::new(), How::Project));
        }
    }

    if ctx.login_shell
        && let Some(shell) = shell_path::login_shell_path(&ctx.discovery_dir())
        && let Some(path) = which(program, &shell).filter(|path| !shim(path))
    {
        return Some(found(path, Vec::new(), How::LoginShell));
    }
    None
}

/// The first toolchain detection of `entry` that answers, remembered across launches
/// ([`remembered`]); `xcrun` is asked only when developer tools are installed.
fn toolchain_detection(entry: &ServerEntry, ctx: &FindContext) -> Option<PathBuf> {
    entry
        .install
        .iter()
        .filter(|recipe| recipe.applies_on(&ctx.platform))
        .find_map(|recipe| {
            let Recipe::Bundled { detect, .. } = recipe else {
                return None;
            };
            let (tool, args) = detect.split_first()?;
            if tool == "xcrun" && !developer_tools_installed() {
                return None;
            }
            let tool = which(tool, &ctx.search_path)?;
            let detection = detect.join(" ");
            let dir = ctx.discovery_dir();
            if let Some(path) = remembered::recall(&dir, &detection, &tool) {
                return Some(path);
            }
            let output = run_bounded(&tool, args, &ctx.neutral_dir(), ctx.detect_timeout)?;
            let path = PathBuf::from(output.lines().next().unwrap_or_default().trim());
            (path.is_absolute() && is_executable(&path)).then(|| {
                remembered::remember(&dir, &detection, &tool, &path);
                path
            })
        })
}

/// Whether macOS has a developer folder (Command Line Tools, Xcode, or `DEVELOPER_DIR`).
/// Without one, `xcrun` and the `/usr/bin` developer shims open a dialog asking to install
/// the tools, which discovery must never cause.
fn developer_tools_installed() -> bool {
    std::env::var_os("DEVELOPER_DIR").is_some()
        || Path::new("/Library/Developer/CommandLineTools/usr/bin").is_dir()
        || Path::new("/Applications/Xcode.app/Contents/Developer").is_dir()
}

/// A macOS `/usr/bin` developer shim (`/usr/bin/clangd`, `/usr/bin/sourcekit-lsp`) for a server
/// the catalog detects through `xcrun`: the shim re-resolves through `xcrun` on every start
/// (196 ms against 18 ms for the real binary, measured 2026-12-10) and asks to install the
/// tools when they are absent, so the toolchain detection finds the real binary instead.
fn is_xcode_shim(path: &Path, entry: &ServerEntry) -> bool {
    cfg!(target_os = "macos")
        && path.parent() == Some(Path::new("/usr/bin"))
        && entry.install.iter().any(|recipe| {
            matches!(recipe, Recipe::Bundled { detect, .. } if detect.first().is_some_and(|t| t == "xcrun"))
        })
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
