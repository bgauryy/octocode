//! Runs one parsed command: the only module that knows every command.
use super::catalog::machine_catalog;
use super::commands::{self, AuthCommand, Command, ConfigCommand};
use super::management::config_management;
use super::output::{emit_error, write_json, write_text};
use super::parse::Args;
use super::tool_call::run_tool;
use super::{
    OutputMode, ToolPackage, cli_host, config, config_view, keep_facts_for, lsp_provision,
    mcp_host, mcp_install, mcp_server, schema, serve, skill, start_failed, stdout_is_terminal,
    system,
};
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::{HostLifetime, HostOptions, ToolRuntime};
use std::io;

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
        ..if routing { mcp_host() } else { cli_host() }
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

/// The exit code of a login or logout; one that succeeded stops the warm
/// servers and waits for them to drain so none remembers the old credential.
async fn credential_changed(code: u8) -> u8 {
    if code == 0 {
        let _ = serve::stop_all_and_wait().await;
    }
    code
}

pub(super) async fn dispatch(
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
            let guide = mcp_server::resources::tool_flow();
            if json_out {
                write_json(&serde_json::json!({ "flow": guide }))
            } else {
                write_text(guide)
            }
        }
        Command::Schema { tool, view, select } => {
            // An agent reads the text, each schema in it as its compact
            // signature; `--json` is the machine form programs parse.
            let (view, select) = (view.as_deref(), select.as_deref());
            let printed =
                machine_catalog(runtime)
                    .map_err(|message| schema::SchemaError { message, exit: 5 })
                    .and_then(|catalog| {
                        if json_out
                            && package == ToolPackage::Graph
                            && tool.as_deref() == Some("__graphRun")
                            && view.is_none()
                            && select.is_none()
                        {
                            return schema::graph_run(catalog).map(|views| write_json(&views));
                        }
                        let machine = package.select(catalog);
                        match tool.as_deref() {
                            Some(name) if !package.owns(name) => {
                                Err(schema::unknown_tool(&machine, package, name))
                            }
                            None if json_out => schema::package_catalog(&machine, view, package)
                                .map(|v| write_json(&v)),
                            None => schema::text::catalog(&machine, view, package)
                                .map(|t| write_text(&t)),
                            Some(name) if json_out => {
                                schema::tool_view(&machine, name, view, select)
                                    .map(|v| write_json(&v))
                            }
                            Some(name) => schema::text::tool(&machine, name, view, select)
                                .map(|t| write_text(&t)),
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
                        write_text(&result.summary())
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
