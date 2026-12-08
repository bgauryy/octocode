//! tinyeditor: code, Git, persistent shells, workspaces and coding agents in one native window.

mod agent;
mod app;
mod editor;
mod host;
mod look;
mod lsp;
mod markdown;
mod scm;
mod shell;
mod terminal;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;

use eframe::egui;
use tiny_config::WorkspaceSpec;

const HELP: &str = "\
tinyeditor [OPTIONS] [FOLDER | WORKSPACE.code-workspace | FILE]

Opens FOLDER, a .code-workspace file, or the Welcome screen in one native window.

  --welcome            Open the Welcome screen with no folder open
  -r, --reuse-window   Switch the most recently active tinyeditor window to the target
  -n, --new-window     Open a new window even when launched without a target
  --profile NAME       Open in an isolated stack profile (<home>/profiles/NAME)
  --trust              Trust FOLDER: let git and the shell run what the folder configures
  --headless           Serve FOLDER's workspace MCP tools headlessly without opening a GUI window
  --agents CMD ...     List and manage personal agent profiles, MCP servers and credentials
                       pi-source [on|off|default|set FILE], workspace-mcp, list, use ID
  --agent-api ID       Serve a personal API agent over ACP on stdin/stdout
  --agent-mcp ID       Serve a personal API agent's chat tools over MCP
  --share-skills DIR    Serve skills under one absolute directory through a resource-only MCP server
  --mcp-server ID      Connect to one enabled personal MCP server over stdin/stdout
  --test-mcp-server ID Open a saved server explicitly for a connection test
  --mcp                Serve the tools of the window open on FOLDER (default: the current
                       folder) to a coding agent, as an MCP server on stdin/stdout
  --pty-daemon         Run the background PTY host that keeps shells alive across restarts
  --install PATH       Copy the color themes of a VS Code extension (a folder or a .vsix
                       file) into the themes folder, then exit. Nothing in it is run.
  --plugin CMD ...     Manage plugins: list, install [--dev] [--yes] <src>, uninstall
                       [--purge-data] <id>, keygen [dir], sign <dir> <key>, check <dir>
  --sandbox CMD ...    Manage isolated agent worktrees: create [--name ID] [FOLDER],
                       list [FOLDER], remove <ID> [FOLDER]
  --keys               Print the keyboard shortcuts, then exit
  -h, --help           Show this help
  -V, --version        Show the version

Files (in ~/.tinyeditor, or the folder TINYEDITOR_HOME names):
  config.toml        theme, font_size, shell, scrollback, menu_bar, [tasks], [lsp], [agent]
  themes/            *.toml themes and VS Code *-color-theme.json files
  plugins/           <name>/plugin.toml + plugin.wasm
  state.redb         recent workspaces, trusted folders, sessions, plugin storage

Environment:
  TINYEDITOR_THEME     Theme name; wins over config.toml
  TINYEDITOR_PLUGINS   Plugin folder; wins over ~/.tinyeditor/plugins
  TINYEDITOR_TIMING    Print startup timings and frame counts to stderr";

static CLI_PROFILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Profile selected via `--profile <name>` on the command line, if any.
pub fn cli_profile() -> Option<&'static str> {
    CLI_PROFILE.get().map(String::as_str)
}

fn effective_cli_home() -> PathBuf {
    let base = tiny_config::home();
    let prof = cli_profile().map(str::to_owned).or_else(|| {
        env("PROFILE")
            .and_then(|s| s.into_string().ok())
            .and_then(|raw| tiny_config::sanitize_profile_name(&raw).ok())
    });
    tiny_config::resolve_profile_home(&base, prof.as_deref()).unwrap_or(base)
}

/// An environment variable of this app, `TINYEDITOR_<name>`. Empty counts as unset.
pub fn env(name: &str) -> Option<OsString> {
    std::env::var_os(format!("TINYEDITOR_{name}")).filter(|value| !value.is_empty())
}

#[expect(
    clippy::print_stderr,
    reason = "the command line's one error line, before any window exists"
)]
fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("tinyeditor: {message}");
    std::process::exit(2);
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "CLI boolean flags parsed directly from argv"
)]
#[derive(Default)]
struct CliFlags {
    target: Option<PathBuf>,
    trust: bool,
    welcome: bool,
    reuse_window: bool,
    new_window: bool,
    install: Option<PathBuf>,
    mcp: bool,
    daemon: bool,
    headless: bool,
}

/// `--keys`: the shortcuts of this platform, then how to change one.
#[expect(clippy::print_stdout, reason = "--keys answers on the terminal")]
fn print_keys() {
    for (command, keys) in shell::commands::with_keys() {
        println!("{:<18} {}", keys.label(), command.title);
    }
    let switch = if cfg!(target_os = "macos") {
        "Cmd+1…9"
    } else {
        "Ctrl+1…9"
    };
    println!("{switch:<18} Switch to that terminal");
    println!("Change a shortcut: Preferences: Open Keyboard Shortcuts");
}

fn share_skills(mut args: impl Iterator<Item = OsString>) {
    let Some(path) = args.next() else {
        fail("--share-skills needs an absolute directory")
    };
    if args.next().is_some() {
        fail("Unexpected arguments after --share-skills DIR");
    }
    if let Err(err) = tiny_agent::skills::serve(std::path::Path::new(&path)) {
        fail(format!("{err:#}"));
    }
}

#[expect(
    clippy::print_stdout,
    reason = "--help, --version, --keys and --install answer on the terminal"
)]
fn parse_cli() -> Option<CliFlags> {
    let mut flags = CliFlags::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{HELP}");
                return None;
            }
            Some("-V" | "--version") => {
                println!("tinyeditor {}", env!("CARGO_PKG_VERSION"));
                return None;
            }
            Some("--keys") => {
                print_keys();
                return None;
            }
            Some("--trust") => flags.trust = true,
            Some("--welcome") => flags.welcome = true,
            Some("-r" | "--reuse-window") => flags.reuse_window = true,
            Some("-n" | "--new-window") => flags.new_window = true,
            Some("--share-skills") => {
                share_skills(args);
                return None;
            }
            Some("--workspace-mcp-server") => {
                if let Err(err) = agent::workspace_mcp_cli::run(args) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some("--mcp") => flags.mcp = true,
            Some("--pty-daemon") => flags.daemon = true,
            Some("--headless") => flags.headless = true,
            Some("--install") => match args.next() {
                Some(path) => flags.install = Some(PathBuf::from(path)),
                None => fail("--install needs the path of an extension folder or .vsix file"),
            },
            Some("--profile") => match args.next().and_then(|s| s.into_string().ok()) {
                Some(raw) => match tiny_config::sanitize_profile_name(&raw) {
                    Ok(clean) => {
                        let _ = CLI_PROFILE.set(clean);
                    }
                    Err(err) => fail(err),
                },
                None => fail("--profile needs a profile name (e.g. rust, python, web)"),
            },
            Some("--plugin") => {
                let home = effective_cli_home();
                if let Err(err) = host::cli::run_plugin_cli(&home, args) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some("--agent-mcp") => {
                if let Err(err) = agent::agent_mcp::run(args, &effective_cli_home()) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some(
                mode @ ("--agent-login" | "--agent-terminal" | "--agent-api" | "--mcp-server"
                | "--test-mcp-server"),
            ) => {
                if let Err(err) = agent::connect_cli::run(mode, args, &effective_cli_home()) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some("--agents") => {
                if let Err(err) = agent::manage_cli::run(&effective_cli_home(), args) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some("--sandbox") => {
                let home = effective_cli_home();
                if let Err(err) = scm::sandbox_cli::run_sandbox_cli(&home, args) {
                    fail(format!("{err:#}"));
                }
                return None;
            }
            Some(option) if option.starts_with('-') => {
                fail(format!("unknown option {option}; see --help"))
            }
            _ => flags.target = Some(PathBuf::from(arg)),
        }
    }
    Some(flags)
}

#[expect(
    clippy::print_stdout,
    reason = "--install prints the installed theme names on stdout"
)]
fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    let Some(flags) = parse_cli() else {
        return Ok(());
    };
    let home = effective_cli_home();

    if flags.daemon {
        if let Err(err) = terminal::daemon::run_daemon(&home) {
            fail(format!("{err:#}"));
        }
        return Ok(());
    }

    if flags.headless {
        if let Err(err) = app::headless::run_headless(&home, flags.target, flags.trust) {
            fail(format!("{err:#}"));
        }
        return Ok(());
    }

    if flags.mcp {
        let cwd = flags
            .target
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let res = tiny_agent::proxy::run_proxy_concurrent(
            std::io::stdin(),
            std::io::stdout().lock(),
            &home,
            &cwd,
        );
        if let Err(err) = res {
            fail(err);
        }
        return Ok(());
    }

    if let Some(source) = flags.install {
        let themes = home.join("themes");
        match look::theme::install::install(&source, &themes) {
            Ok(names) => {
                for name in names {
                    println!("Installed theme \"{name}\". Use it with: theme = \"{name}\"");
                }
                return Ok(());
            }
            Err(err) => fail(format!("{err:#}")),
        }
    }

    if flags.reuse_window && !flags.new_window {
        let resolved = flags
            .target
            .as_ref()
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()));
        if app::workspace::handoff::try_handoff_to_existing_window(
            &home,
            resolved.as_deref(),
            flags.trust,
        ) {
            return Ok(());
        }
    }

    let (spec, initial_file) = resolve_initial_target(&flags);
    let title = if spec.is_empty() {
        "tinyeditor".to_owned()
    } else {
        format!("{} — tinyeditor", spec.display_name())
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            .with_active(env("SMOKE").is_none() || env("SMOKE_FOCUS").is_some()),
        ..Default::default()
    };
    let trust = flags.trust;
    eframe::run_native(
        "tinyeditor",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new_spec(
                cc,
                spec,
                initial_file,
                trust,
                started,
            )))
        }),
    )
}

fn resolve_initial_target(flags: &CliFlags) -> (WorkspaceSpec, Option<PathBuf>) {
    if flags.welcome {
        return (WorkspaceSpec::NoWorkspace, None);
    }
    let gui_empty_launch = flags.target.is_none()
        && env("SMOKE").is_none()
        && (!std::io::stdin().is_terminal() || flags.new_window);
    if gui_empty_launch {
        return (WorkspaceSpec::NoWorkspace, None);
    }
    let raw = flags
        .target
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let canon = raw.canonicalize().unwrap_or(raw);
    if tiny_config::is_workspace_file(&canon) || canon.is_dir() {
        match WorkspaceSpec::from_open_target(&canon) {
            Ok(spec) => (spec, None),
            Err(err) => fail(format!("{err:#}")),
        }
    } else if canon.is_file() {
        let parent = canon
            .parent()
            .map_or_else(|| PathBuf::from("."), PathBuf::from);
        (WorkspaceSpec::SingleFolder(parent), Some(canon))
    } else {
        fail(format!(
            "{} is not a folder or .code-workspace file",
            canon.display()
        ));
    }
}
