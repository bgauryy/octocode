//! MCP install for all supported clients: the server runs from npm through
//! `--method` (`npx -y @octocodeai/octocode-mcp@latest` by default, or bunx/pnpm), never
//! `octo mcp`. JSON clients use their native server map; codex writes
//! `[mcp_servers.octocode]` TOML.
//! `--scope` picks the config file the way the config view does
//! ([`mcp_manage::target`]); `--list` reports each client's entry and
//! `--remove` deletes it.
mod apply;
mod clients;
mod dry_run;
use super::mcp_clients::{self, CLIENTS};
use super::mcp_manage::{self, Method, ServerSpec};
pub(super) use apply::valid_server;
use apply::{install, is_valid_rollback_target, rollback_destination};
use clients::{client_status, list_clients, select_client, unknown_client_message};
use dry_run::{Existing, already_installed, command_line, dry_run_report, dry_run_text};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::config::ToolPreset;
use octocode_runtime_base::execution::availability::preset_lists;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::exit::ExitClass;
use serde_json::json;
use std::io::{self, IsTerminal};
use std::path::PathBuf;

/// The env name bound to the `local.enabled` config key (`OCTOCODE_ENABLE_LOCAL`).
pub(super) fn local_enabled_env() -> Option<&'static str> {
    octocode_runtime_base::config::field::LOCAL_ENABLED.env_name()
}

/// The env name bound to the `tools.preset` config key (`OCTOCODE_TOOLS_PRESET`).
pub(super) fn tools_preset_env() -> Option<&'static str> {
    octocode_runtime_base::config::field::TOOLS_PRESET.env_name()
}

/// `--preset` takes the contract's `tools.preset` values, and only those.
fn preset_values() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(
        octocode_runtime_base::config::field::TOOLS_PRESET
            .values
            .iter()
            .copied(),
    )
}

/// The preset an entry's env names, when it is one other than `default`.
pub(super) fn entry_preset<'a>(env: impl Fn(&str) -> Option<&'a str>) -> Option<ToolPreset> {
    tools_preset_env()
        .and_then(env)
        .and_then(|value| {
            serde_json::from_value::<ToolPreset>(serde_json::Value::String(value.to_lowercase()))
                .ok()
        })
        .filter(|preset| *preset != ToolPreset::Default)
}

/// Whether an entry's own env turns the local tools on: a preset other than
/// `default` decides alone, as the server applies it; otherwise
/// `OCTOCODE_ENABLE_LOCAL`.
pub(super) fn entry_lists_local_tools<'a>(env: impl Fn(&str) -> Option<&'a str> + Copy) -> bool {
    entry_preset(env)
        .and_then(|preset| preset_lists(preset, ToolId::LocalSearch))
        .unwrap_or_else(|| local_enabled_env().and_then(env) == Some("true"))
}

/// The GitHub token env var `--pass-env` forwards; one of the config
/// contract's `ENV_TOKEN_VARS` (a unit test pins that).
const PASS_ENV_TOKEN: &str = octocode_runtime_base::config::environment::GITHUB_TOKEN;

fn resolve_native_command() -> String {
    std::env::current_exe()
        .ok()
        .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe))
        .filter(|exe| {
            exe.is_file()
                && exe.file_stem().and_then(std::ffi::OsStr::to_str) == Some("octocode-mcp")
        })
        .map(|exe| exe.to_string_lossy().into_owned())
        .unwrap_or_else(|| "octocode-mcp".to_owned())
}

fn server_spec(args: &InstallArgs) -> ServerSpec {
    let mut spec = if args.native {
        ServerSpec::native_bin(resolve_native_command())
    } else {
        ServerSpec::new(args.method)
    };
    if args.pass_env {
        for key in local_enabled_env()
            .into_iter()
            .chain(tools_preset_env())
            .chain([PASS_ENV_TOKEN])
        {
            if let Ok(value) = std::env::var(key)
                && !value.is_empty()
            {
                spec.env.insert(key.to_owned(), value);
            }
        }
    }
    if let (Some(enabled), Some(key)) = (args.enable_local, local_enabled_env()) {
        spec.env.insert(
            key.to_owned(),
            if enabled { "true" } else { "false" }.to_owned(),
        );
    }
    if let (Some(preset), Some(key)) = (&args.preset, tools_preset_env()) {
        spec.env.insert(key.to_owned(), preset.clone());
    }
    spec
}

/// Which of a client's config files an entry goes in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, clap::ValueEnum)]
pub(super) enum Scope {
    /// The client's user config: every project.
    #[default]
    Home,
    /// The project config file under the current directory (e.g. `.cursor/mcp.json`).
    Workspace,
    /// Claude Code only: this directory's section of the user config.
    Local,
}

impl Scope {
    const fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Workspace => "workspace",
            Self::Local => "local",
        }
    }
}

/// `octocode-mcp install`: add the Octocode MCP server to an agent client's configuration.
#[derive(clap::Args, Debug, Default)]
pub(super) struct InstallArgs {
    /// Client id from `--list`, e.g. `claude-code`, `cursor`, `claude-desktop`.
    #[arg(long, value_name = "ID")]
    pub ide: Option<String>,
    /// Config file to edit; `--list` shows which clients support each scope.
    #[arg(long, value_enum, default_value_t)]
    pub scope: Scope,
    /// Remove the Octocode entry; an entry install did not write needs --force.
    #[arg(long, conflicts_with_all = ["check", "enable_local", "preset", "pass_env", "method", "native"])]
    pub remove: bool,
    /// Overwrite (or, with --remove, delete) an entry that differs from the one install writes.
    #[arg(long)]
    pub force: bool,
    /// Preview the config that would be written without making any changes.
    #[arg(long)]
    pub dry_run: bool,
    /// Verify that the MCP config already contains a valid Octocode entry.
    #[arg(long)]
    pub check: bool,
    /// List every client with its Octocode entry status and config path at --scope.
    #[arg(long)]
    pub list: bool,
    /// Print JSON: the global `--json`.
    #[arg(skip)]
    pub json: bool,
    /// Whether a GitHub token is found (as `auth status` selects one); set by
    /// the dispatcher. Without one, a written entry's next steps say how to
    /// add one.
    #[arg(skip)]
    pub github_token: bool,
    /// Override whether local (filesystem) tools are enabled in the MCP server.
    #[arg(long)]
    pub enable_local: Option<bool>,
    /// The tool set the MCP server lists (`tools.preset`): default leaves it to the
    /// other settings; full, local and github override them.
    #[arg(long, value_name = "PRESET", value_parser = preset_values())]
    pub preset: Option<String>,
    /// Copy GITHUB_TOKEN, OCTOCODE_ENABLE_LOCAL and OCTOCODE_TOOLS_PRESET from this shell into
    /// the entry's env; the client config then stores the token in plain text.
    #[arg(long)]
    pub pass_env: bool,
    /// Installation runner.
    #[arg(long, value_enum, default_value_t)]
    pub method: Method,
    /// Write the direct native `octocode-mcp` binary path instead of an npm package runner (`npx`/`bunx`/`pnpm`).
    #[arg(long, conflicts_with = "method")]
    pub native: bool,
    /// Restore a client config from the `.bak` file an earlier install left beside it.
    #[arg(long, value_name = "FILE")]
    pub rollback: Option<String>,
}

pub(super) fn run(mut args: InstallArgs) -> u8 {
    // Rollback mode: restore the backup an earlier install left beside the config
    if let Some(ref bak_str) = args.rollback {
        let bak = PathBuf::from(bak_str);
        if bak.extension().and_then(|value| value.to_str()) != Some("bak") {
            return fail(
                ErrorCode::InvalidInput,
                "rollback: expected a .bak backup file",
                args.json,
            );
        }
        let dest = rollback_destination(&bak);
        if !is_valid_rollback_target(&bak, &dest) {
            return fail(
                ErrorCode::InvalidInput,
                "rollback: target must be a JSON or TOML client configuration file outside system directories",
                args.json,
            );
        }
        if !bak.exists() {
            return fail(
                ErrorCode::NotFound,
                &format!("rollback: backup file not found: {}", bak.display()),
                args.json,
            );
        }
        if args.dry_run {
            if args.json {
                return super::write_json(
                    &json!({"success": true, "dryRun": true, "restored": dest, "from": bak}),
                );
            }
            println!("Would restore {} from {}", dest.display(), bak.display());
            return 0;
        }
        let restore = (|| {
            use octocode_runtime_base::config::{
                config_revision, read_private_config, replace_private_config,
            };
            let backup = read_private_config(&bak)?
                .ok_or_else(|| std::io::Error::other("Backup is missing."))?;
            let current = read_private_config(&dest)?;
            replace_private_config(&dest, &config_revision(current.as_deref()), &backup, false)
                .map(|(changed, _)| changed)
        })();
        return match restore {
            Ok(_) if args.json => {
                super::write_json(&json!({"success": true, "restored": dest, "from": bak}))
            }
            Ok(_) => {
                println!("Restored {} from {}", dest.display(), bak.display());
                0
            }
            Err(e) => fail(
                ErrorCode::ExecutionFailed,
                &format!("rollback: {e}"),
                args.json,
            ),
        };
    }
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            super::emit_error(
                ErrorCode::ExecutionFailed,
                &format!("Cannot read the current directory: {error}"),
                args.json,
            );
            return 5;
        }
    };
    let statuses = || {
        CLIENTS
            .iter()
            .map(|client| client_status(client, args.scope, &cwd))
            .collect::<Vec<_>>()
    };
    if args.list {
        return list_clients(args.scope, &statuses(), args.json);
    }
    if args.ide.is_none() && !args.json && io::stdin().is_terminal() && io::stdout().is_terminal() {
        let labels = statuses()
            .iter()
            .map(|status| format!("{} ({})", status.id, status.status))
            .collect::<Vec<_>>();
        match select_client(&labels, &mut io::stdin().lock(), &mut io::stderr().lock()) {
            Ok(Some(id)) => args.ide = Some(id.to_owned()),
            Ok(None) => return 0,
            Err(error) => {
                super::emit_error(
                    ErrorCode::ExecutionFailed,
                    &format!("Cannot select a client: {error}"),
                    false,
                );
                return 5;
            }
        }
    }
    let Some(requested_ide) = args.ide.as_deref().filter(|value| !value.is_empty()) else {
        super::emit_error(
            ErrorCode::InvalidInput,
            "Usage: octocode-mcp install --ide <id> [--scope home|workspace|local] [--check|--remove] [--force] [--dry-run] [--json]; clients: octocode-mcp install --list",
            args.json,
        );
        return 2;
    };
    let Some(client) = mcp_clients::client(requested_ide) else {
        super::emit_error(
            ErrorCode::InvalidInput,
            &unknown_client_message(requested_ide),
            args.json,
        );
        return 2;
    };
    if !client.scopes().any(|scope| scope == args.scope.name()) {
        super::emit_error(
            ErrorCode::InvalidInput,
            &format!(
                "{} has no {} scope; it supports --scope {}",
                client.id,
                args.scope.name(),
                client.scopes().collect::<Vec<_>>().join(", ")
            ),
            args.json,
        );
        return 2;
    }
    let target = match mcp_manage::target(client.id, args.scope.name(), &cwd) {
        Ok(target) => target,
        Err(message) => return fail(ErrorCode::ExecutionFailed, message.as_str(), args.json),
    };
    match install(&target, &args) {
        Ok(code) => code,
        Err(message) => fail(ErrorCode::ExecutionFailed, &message, args.json),
    }
}

/// Report a failure of this command (a JSON envelope under `--json`, text
/// on stderr otherwise) and give the exit code of the error's class.
fn fail(code: ErrorCode, message: &str, json: bool) -> u8 {
    super::emit_error(code, message, json);
    super::exit_code(ExitClass::Failed(
        octocode_runtime_base::id::error_codes::class(code),
    ))
}

#[cfg(test)]
mod tests;
