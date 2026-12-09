//! tinyeditor: code, Git, persistent shells, workspaces and coding agents in one native window.
#![deny(unsafe_code)]

mod agent;
mod app;
mod editor;
mod host;
mod lsp;
mod markdown;
mod scm;
mod shell;
mod terminal;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;

use eframe::egui;
use tiny_core::config::WorkspaceSpec;

const HELP: &str = "\
tinyeditor [OPTIONS] [FOLDER | WORKSPACE.code-workspace | FILE]

Opens FOLDER, a .code-workspace file, or the Welcome screen in one native window.

  --welcome            Open the Welcome screen with no folder open
  -r, --reuse-window   Switch the most recently active tinyeditor window to the target
  -n, --new-window     Open a new window even when launched without a target
  --profile NAME       Open in an isolated stack profile (<home>/profiles/NAME)
  --trust              Trust FOLDER: let git and the shell run what the folder configures
  --headless [FOLDER]  Serve FOLDER's workspace MCP tools headlessly without opening a GUI window
  --agents CMD ...     Manage agent profiles, MCP servers, Pi sources and credentials
                       list, use ID, save-profile ID, save-server ID, remove-profile ID,
                       remove-server ID, set-key ..., pi-source ..., import-pi FILE, workspace-mcp
  --agent-api ID       Serve a personal API agent over ACP on stdin/stdout
  --agent-mcp ID       Serve a personal API agent's chat tools over MCP
  --share-skills DIR    Serve skills under one absolute directory through a resource-only MCP server
  --workspace-skills  Serve skills for the trusted workspace attached through TINYEDITOR_SOCKET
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
    let base = tiny_core::config::home();
    let prof = cli_profile().map(str::to_owned).or_else(|| {
        tiny_core::app_env("PROFILE")
            .and_then(|s| s.into_string().ok())
            .and_then(|raw| tiny_core::config::sanitize_profile_name(&raw).ok())
    });
    tiny_core::config::resolve_profile_home(&base, prof.as_deref()).unwrap_or(base)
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

/// The app's icon, the octopus robot, for the window and the Dock. Drawn by
/// `scripts/make-icon.py`; without it the window gets the toolkit's default icon.
fn app_icon() -> egui::IconData {
    let png = include_bytes!("../assets/icon/icon-256.png");
    image::load_from_memory_with_format(png, image::ImageFormat::Png).map_or_else(
        |_| egui::IconData::default(),
        |icon| {
            let icon = icon.into_rgba8();
            let (width, height) = icon.dimensions();
            egui::IconData {
                rgba: icon.into_raw(),
                width,
                height,
            }
        },
    )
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
    if let Err(err) = tiny_core::agent::mcp::skills_server::serve(std::path::Path::new(&path)) {
        fail(format!("{err:#}"));
    }
}

fn run_subcommand(res: anyhow::Result<()>) -> Option<CliFlags> {
    if let Err(err) = res {
        fail(format!("{err:#}"));
    }
    None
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
            Some("--workspace-skills") => {
                return run_subcommand(tiny_core::agent::connect_cli::workspace_skills(args));
            }
            Some("--workspace-mcp-server") => {
                return run_subcommand(tiny_core::agent::workspace_mcp_cli::run(args));
            }
            Some("--mcp") => flags.mcp = true,
            Some("--pty-daemon") => flags.daemon = true,
            Some("--headless") => flags.headless = true,
            Some("--install") => match args.next() {
                Some(path) => flags.install = Some(PathBuf::from(path)),
                None => fail("--install needs the path of an extension folder or .vsix file"),
            },
            Some("--profile") => match args.next().and_then(|s| s.into_string().ok()) {
                Some(raw) => match tiny_core::config::sanitize_profile_name(&raw) {
                    Ok(clean) => {
                        let _ = CLI_PROFILE.set(clean);
                    }
                    Err(err) => fail(err),
                },
                None => fail("--profile needs a profile name (e.g. rust, python, web)"),
            },
            Some("--plugin") => {
                return run_subcommand(tiny_core::plugin_host::cli::run_plugin_cli(
                    &effective_cli_home(),
                    args,
                ));
            }
            Some("--agent-mcp") => {
                return run_subcommand(tiny_core::agent::agent_mcp::run(
                    args,
                    &effective_cli_home(),
                ));
            }
            Some(
                mode @ ("--agent-login" | "--agent-terminal" | "--agent-api" | "--mcp-server"
                | "--test-mcp-server"),
            ) => {
                return run_subcommand(tiny_core::agent::connect_cli::run(
                    mode,
                    args,
                    &effective_cli_home(),
                ));
            }
            Some("--agents") => {
                return run_subcommand(tiny_core::agent::manage_cli::run(
                    &effective_cli_home(),
                    args,
                ));
            }
            Some("--sandbox") => {
                return run_subcommand(tiny_core::plugin_host::sandbox_cli::run_sandbox_cli(
                    &effective_cli_home(),
                    args,
                ));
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
    let drafts = tiny_core::crash::install(&tiny_core::config::home());

    if flags.daemon {
        if let Err(err) = terminal::daemon::run_daemon(&home) {
            fail(format!("{err:#}"));
        }
        return Ok(());
    }

    if flags.headless {
        if let Err(err) = tiny_core::headless::run_headless(&home, flags.target, flags.trust) {
            fail(format!("{err:#}"));
        }
        return Ok(());
    }

    if flags.mcp {
        let cwd = flags
            .target
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let res = tiny_core::agent::proxy::run_proxy_concurrent(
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
        match app::themes::install::install(&source, &themes) {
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
    let title = app::workspace::window_title(&spec);
    let creator = app::App::creator(spec, initial_file, flags.trust, started, drafts);
    let isolate_pointer = tiny_core::app_env("TIMING").is_some()
        && tiny_core::app_env("BUDGET_INPUT").as_deref() == Some(std::ffi::OsStr::new("isolated"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            .with_icon(app_icon())
            .with_mouse_passthrough(isolate_pointer)
            .with_active(
                !isolate_pointer
                    && (tiny_core::app_env("SMOKE").is_none()
                        || tiny_core::app_env("SMOKE_FOCUS").is_some()),
            ),
        #[cfg(target_os = "macos")]
        event_loop_builder: isolate_pointer.then(|| -> eframe::EventLoopBuilderHook {
            Box::new(|builder| {
                use winit::platform::macos::EventLoopBuilderExtMacOS as _;

                // Winit applies application activation separately from viewport focus.
                builder.with_activate_ignoring_other_apps(false);
            })
        }),
        ..Default::default()
    };
    eframe::run_native("tinyeditor", options, creator)
}

fn resolve_initial_target(flags: &CliFlags) -> (WorkspaceSpec, Option<PathBuf>) {
    if flags.welcome {
        return (WorkspaceSpec::NoWorkspace, None);
    }
    let gui_empty_launch = flags.target.is_none()
        && tiny_core::app_env("SMOKE").is_none()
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
    if tiny_core::config::is_workspace_file(&canon) || canon.is_dir() {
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

#[cfg(test)]
mod icon_tests {
    #[test]
    fn the_embedded_icon_decodes_to_a_square_picture() {
        let icon = super::app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        // The corners are outside the rounded square: transparent.
        assert_eq!(icon.rgba[3], 0);
    }
}
