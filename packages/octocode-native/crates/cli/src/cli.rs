mod all_pages;
mod catalog;
mod commands;
mod config;
mod config_view;
mod lean;
mod lines;
mod lsp_provision;
mod management;
mod mcp_clients;
mod mcp_install;
mod mcp_manage;
mod mcp_server;
mod output;
mod parse;
mod schema;
mod scratch;
mod serve;
mod skill;
mod system;
mod token_notice;
mod tool_call;
mod tool_package;
use catalog::machine_catalog;
use clap::Parser;
use commands::{AuthCommand, Command, ConfigCommand};
use management::config_management;
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::{HostLifetime, HostOptions, RuntimeError, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
use output::exit_code;
pub(super) use output::{write_json, write_text};
use parse::emit_error;
pub(crate) use parse::parse_args;
use std::io::{self};
use tool_call::run_tool;
use tool_package::ToolPackage;

/// The package version with the tool contract's fingerprint as build
/// metadata (`20.2.0+01a553b7`), so a stale build, an MCP server or the CLI
/// alike, is told apart from a current one by its version.
fn build_version() -> String {
    let fingerprint = octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT;
    format!(
        "{}+{}",
        env!("CARGO_PKG_VERSION"),
        fingerprint.get(..8).unwrap_or(fingerprint)
    )
}

/// The build profile: a dev-profile build (`build:dev`) runs with debug
/// assertions and unoptimized code, so its timings are not a release build's.
const BUILD_PROFILE: &str = if cfg!(debug_assertions) {
    "debug"
} else {
    "release"
};

/// What `--version --json` prints: the command, its version
/// ([`build_version`]) and its build profile ([`BUILD_PROFILE`]).
fn version_json(package: ToolPackage) -> serde_json::Value {
    serde_json::json!({
        "name": package.cli(),
        "version": build_version(),
        "profile": BUILD_PROFILE,
    })
}

#[derive(Parser)]
#[command(
    name = "octocode-mcp",
    version = build_version(),
    about = "Native Octocode research tools",
    after_help = ROOT_HELP_AFTER
)]
pub(crate) struct Args {
    #[arg(skip)]
    package: ToolPackage,
    #[command(subcommand)]
    command: Command,
    /// Print JSON instead of text: indented on a terminal, one line on a pipe.
    #[arg(long, global = true)]
    json: bool,
}

/// The first lines of both root helps: the command's uses. Run bare in a
/// terminal it prints this help, so the help first says that an MCP client
/// runs it bare.
fn root_uses() -> String {
    let cli = ToolPackage::Research.cli();
    let uses = [
        (
            cli.to_owned(),
            "run by an MCP client (stdin not a terminal): the MCP server",
        ),
        (format!("{cli} mcp"), "the MCP server, started by hand"),
        (
            format!("{cli} <command>"),
            "the CLI: a tool, schema, auth, config, install, ...",
        ),
    ];
    let width = uses.iter().map(|(form, _)| form.len()).max().unwrap_or(0);
    let lines = uses
        .iter()
        .map(|(form, what)| format!("  {form:width$}  {what}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("Octocode research tools: the MCP server and the CLI in one command.\n{lines}")
}

/// The long root help, composed by `help_command`: the uses
/// ([`root_uses`]), this opening (routing and the call envelope), each
/// listed tool's required fields, then the tail, so the fields are read
/// before the output rules.
const ROOT_HELP_HEAD: &str = r#"Route by where the evidence is: this checkout (local tools, lspSearch), a package
(artifactSearch), another repo (gh tools); read the deciding span before a claim.
Which tool, how little to ask for: schema --view flow.

Tools: one JSON envelope: {"queries":[…]}, optionally with "responseChars" (page
size target; the rest pages, nothing dropped), or {"cursor":"…"} alone. One subject
per call, stated once beside queries or the cursor: "mainGoal" (the user's
question; clasify's judge reads it) and "reasoning" (why this call). --input
FILE|- reads the same JSON from a file or stdin; clasify --content - reads one
row's text from stdin."#;

/// The long root help after the required fields: discovery and output rules.
const ROOT_HELP_TAIL: &str = r#"Discovery, smallest first: schema <tool> --view variants (operations, required
fields, an example); schema <tool> (every field); schema --view full (all tools).
All tools run here, MCP opt-ins included, for example:
  ghCloneRepo '{"queries":[{"owner":"o","repo":"r"}]}', then local tools at location.path.

Output: text, on a terminal or a pipe; --json prints JSON.
For a single tool page, --lean prints compact JSON with one success under data.
Text shows control characters as pictures (␛, ␇, ␊); --json keeps them exact.
Text on stdout: search hits (line:text, context line-text), sites and outlines
under their file's path once, a lone one as path:line:…; path:N is always a line,
and [ … ] after a line or path lists its other fields; a text field every hit of
a file holds (role call) prints where its value changes and holds for the hits
after it. Files sharing a directory, hits and listings alike, print relative to
the # root: line before them. Counts by file are a table,
count first. A listing puts entries under their dir/ (one entry: dir/entry).
Any other result is indented key: value lines (a read's numbered lines
unindented); a field every item of a list shares follows the list's key in
[ … ]. Fractions print to 4 significant digits (--json keeps them exact). A
batch heads each row with ## results[N] (N: its query's place) and names it
on each of its # lines; objects every row shares print once before the rows.
After each row's content, as # lines on stdout: its status unless ok (empty,
error, outOfRange), each page state (length of total unit, after
offset), its warnings and hints, then the commands to run next. So stdout
alone tells no hits, a failure and a first page apart, and says how to read
the answer.
Every stderr line is a # note: the row's counters on one line, related leads
and notices, and progress when stderr is a terminal.
Errors: a failed row as above. A call rejected before it runs (invalid input,
timeout) prints the same way: errorCode and error, then # status: error; with
--json, the JSON envelope. Both are on stdout.
Exits: 0 success, 1 empty, 2 correctInput (invalid input or a missing target),
4 refused (auth, permission, policy), 5 unservable, 6 restart (stale page or
edit conflict), 7 transient (a retry can help), 130 interrupted. Every error row
states its errorClass. A batch exits 2 if any row is correctInput, else 4 if any
is refused, else 6 if any is restart, else 5 if any is unservable, else 7 when
every failure is transient, else 1 only when every row is empty or out of range,
else 0; stdout still carries every row's result.
More pages still exit 0: the reply ends with a # next: command while more remains; run it until none does."#;

/// The last lines of both root helps.
const ROOT_HELP_AFTER: &str = "Run: octocode-mcp <tool> '<json>' or --input FILE|-\nUse --help for output rules and exit codes; <tool> --help for JSON examples.";

/// How a command answers: JSON for `--json`, else text, on a terminal and a
/// pipe alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OutputMode {
    /// The command prints JSON.
    pub(super) json: bool,
    /// Project a successful single tool row at final render only.
    pub(super) lean: bool,
}

impl From<bool> for OutputMode {
    /// A command's explicit choice: JSON for `--json`, else text.
    fn from(json: bool) -> Self {
        Self { json, lean: false }
    }
}

fn stdout_is_terminal() -> bool {
    use std::io::IsTerminal;
    io::stdout().is_terminal()
}

/// Whether a person is at this terminal and can see a window opened from it.
fn interactive_session() -> bool {
    use std::io::IsTerminal;
    stdout_is_terminal()
        && io::stdin().is_terminal()
        && config_view::can_show_window(|name| std::env::var_os(name))
}

pub(crate) async fn run(args: Args) -> u8 {
    let Args {
        command,
        json,
        package,
    } = args;
    let mode = OutputMode::from(json);
    let json_out = mode.json;
    let command = match command {
        Command::Config {
            command:
                Some(ConfigCommand::View {
                    no_open,
                    idle_timeout,
                }),
            ..
        } => {
            return config_view::run(no_open, idle_timeout, json_out).await;
        }
        Command::Config {
            command: None,
            manage: false,
            ..
        } if !json_out && interactive_session() => {
            return config_view::run(false, commands::VIEW_IDLE_SECONDS, false).await;
        }
        Command::Serve { stdio: true, .. } => return serve::run_stdio().await,
        Command::Serve {
            socket: Some(socket),
            ..
        } => return serve::run(&socket).await,
        Command::Serve {
            socket: None,
            stdio: false,
        } => return 2,
        Command::Mcp { signatures } => mcp_server::run(signatures).await,
        Command::Tool(tool) => return run_tool(tool, mode).await,
        Command::Install(args)
            if args.list
                || args.check
                || args.remove
                || args.dry_run
                || args.rollback.is_some() =>
        {
            return mcp_install::run(mcp_install::InstallArgs {
                json: mode.json,
                github_token: true,
                ..args
            });
        }
        command => command,
    };
    // A pre-discovery hint reflects the MCP surface, which can be narrower than the CLI.
    let routing = matches!(&command, Command::Schema { tool: None, view: Some(view), .. } if view == "routing");
    let runtime = match ToolRuntime::from_host(HostOptions {
        lifetime: HostLifetime::OneCall,
        ..if routing {
            mcp_server::mcp_host()
        } else {
            cli_host()
        }
    }) {
        Ok(runtime) => runtime,
        Err(error) => return start_failed(&error, mode),
    };
    keep_facts_for(&runtime);
    let result = if routing {
        let hint = mcp_server::routing(&runtime, package);
        if json_out {
            write_json(&serde_json::json!({ "routing": hint }))
        } else {
            write_text(&hint)
        }
    } else {
        dispatch(command, &runtime, mode, package).await
    };
    runtime.close().await;
    result
}

/// The CLI's runtime host: this process's environment and directory.
fn cli_host() -> HostOptions {
    HostOptions {
        surface: RuntimeSurface::Cli,
        ..HostOptions::default()
    }
}

/// A runtime this process built saves local results for reuse: keep what the
/// process learns about the machine (which binary a rustup proxy runs) under
/// its home for the processes after this one, so the next MCP server lists
/// its tools without starting rustup. The first such runtime names the home
/// ([`octocode_engine::host::keep_facts_under`]).
pub(in crate::cli) fn keep_facts_for(runtime: &ToolRuntime) {
    let config = runtime.config();
    if octocode_runtime_base::config::saves_cached_local_results(&config.resolved) {
        octocode_engine::host::keep_facts_under(config.home.clone());
    }
}

/// The exit code of a login or logout; one that succeeded stops the warm
/// servers and waits for them to drain so none remembers the old credential.
async fn credential_changed(code: u8) -> u8 {
    if code == 0 {
        let _ = serve::stop_all_and_wait().await;
    }
    code
}

/// A runtime that could not start: its error in the command's output mode.
fn start_failed(error: &RuntimeError, mode: OutputMode) -> u8 {
    emit_error(error.code, &error.message, mode);
    exit_code(error.exit_class())
}

async fn dispatch(
    command: Command,
    runtime: &ToolRuntime,
    mode: OutputMode,
    package: ToolPackage,
) -> u8 {
    let json_out = mode.json;
    match command {
        Command::Schema {
            tool: None, view, ..
        } if view.as_deref() == Some("flow") => {
            // A closed pipe (`| head`) is not a failure of the guide.
            let _ = std::io::Write::write_all(
                &mut std::io::stdout(),
                mcp_server::resources::tool_flow().as_bytes(),
            );
            0
        }
        Command::Schema { tool, view, select } => {
            // An agent reads the text, each schema in it as its compact
            // signature; `--json` is the machine form programs parse.
            let (view, select) = (view.as_deref(), select.as_deref());
            let printed = machine_catalog(runtime)
                .map(|catalog| package.select(catalog))
                .map_err(|message| schema::SchemaError { message, exit: 5 })
                .and_then(|machine| match tool.as_deref() {
                    Some(name) if !package.owns(name) => {
                        Err(schema::unknown_tool(&machine, package, name))
                    }
                    None if json_out => {
                        schema::package_catalog(&machine, view, package).map(|v| write_json(&v))
                    }
                    None => schema::text::catalog(&machine, view, package).map(|t| write_text(&t)),
                    Some(name) if json_out => {
                        schema::tool_view(&machine, name, view, select).map(|v| write_json(&v))
                    }
                    Some(name) => {
                        schema::text::tool(&machine, name, view, select).map(|t| write_text(&t))
                    }
                });
            match printed {
                Ok(code) => code,
                Err(error) => {
                    let code = if error.exit == 2 {
                        ErrorCode::InvalidInput
                    } else {
                        ErrorCode::Contract
                    };
                    emit_error(code, &error.message, mode);
                    error.exit
                }
            }
        }
        Command::Config {
            command, manage, ..
        } => {
            if manage {
                return config_management(runtime);
            }
            match command {
                Some(ConfigCommand::Home) => config::home(runtime, json_out),
                Some(ConfigCommand::List) => config::list(runtime, json_out),
                Some(ConfigCommand::Get { key }) => config::get(runtime, &key, json_out),
                Some(ConfigCommand::Set { key, value, stdin }) => {
                    config::set(runtime, config::env_key(&key), value, stdin, json_out)
                }
                Some(ConfigCommand::Unset { key }) => {
                    config::unset(runtime, config::env_key(&key), json_out)
                }
                Some(ConfigCommand::Check { key }) => config::check(runtime, &key, json_out).await,
                // `config view` returns from `run` before the runtime starts.
                Some(ConfigCommand::View { .. }) | None => config::show(runtime, json_out),
            }
        }
        Command::Auth { command } => match command {
            AuthCommand::Status => system::auth_status(runtime, json_out).await,
            AuthCommand::Login {
                hostname,
                force,
                refresh,
            } => {
                credential_changed(
                    system::login(runtime, hostname.as_deref(), force, refresh, json_out).await,
                )
                .await
            }
            AuthCommand::Logout => credential_changed(system::logout(runtime, json_out)).await,
        },
        Command::Cache {
            command: commands::CacheCommand::Clear,
        } => {
            if let Err(message) = serve::stop_all_and_wait().await {
                emit_error(ErrorCode::ExecutionFailed, &message, mode);
                return 5;
            }
            match runtime.clear_caches().await {
                Ok(result) => {
                    if json_out {
                        match serde_json::to_value(result) {
                            Ok(value) => write_json(&value),
                            Err(error) => {
                                emit_error(ErrorCode::ExecutionFailed, &error.to_string(), mode);
                                5
                            }
                        }
                    } else {
                        write_text(&format!(
                            "Removed {} cache directories. Clone checkouts and graph snapshots were kept. Restart separate MCP processes to discard their in-memory caches.",
                            result.removed.len()
                        ))
                    }
                }
                Err(error) => start_failed(&error, mode),
            }
        }
        Command::Skill { command } => skill::run(runtime, command, json_out).await,
        Command::Install(args) => {
            // Only a written entry reports it (its next steps, or JSON
            // `githubToken`); a lookup that failed does not claim there is none.
            let writes = !(args.list || args.check || args.remove || args.dry_run)
                && args.rollback.is_none();
            let github_token = !writes || runtime.github_token_found().await != Some(false);
            mcp_install::run(mcp_install::InstallArgs {
                json: json_out,
                github_token,
                ..args
            })
        }
        Command::LspServer { command } => lsp_provision::run(runtime, command, json_out).await,
        // Handled in `run` before the runtime starts.
        Command::Tool(_) | Command::Serve { .. } | Command::Mcp { .. } => 2,
    }
}

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_flags_tests;
