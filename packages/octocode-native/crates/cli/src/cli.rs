//! The command line. This file declares the modules and holds what they
//! share: the version, the output mode and the runtime host. It runs no
//! command: [`parse`] reads the arguments and [`dispatch`] runs them, so a
//! command that uses a shared piece does not depend on every other command.
mod all_pages;
mod catalog;
mod commands;
mod config;
mod config_view;
pub(super) mod dispatch;
mod interrupt;
mod lean;
mod lines;
mod lsp_provision;
mod management;
mod mcp_clients;
mod mcp_install;
mod mcp_manage;
mod mcp_server;
mod output;
pub(super) mod parse;
mod schema;
mod scratch;
mod serve;
mod skill;
mod system;
mod token_notice;
mod tool_call;
mod tool_package;
use octocode_native::runtime::{HostOptions, RuntimeError, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
use output::{emit_error, exit_code};
pub(super) use output::{write_json, write_text};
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
    std::io::stdout().is_terminal()
}

/// The CLI's runtime host: this process's environment and directory.
fn cli_host() -> HostOptions {
    HostOptions {
        surface: RuntimeSurface::Cli,
        ..HostOptions::default()
    }
}

/// The MCP server's runtime host: this process's environment and directory.
fn mcp_host() -> HostOptions {
    HostOptions {
        surface: RuntimeSurface::Mcp,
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

/// A runtime that could not start: its error in the command's output mode.
fn start_failed(error: &RuntimeError, mode: OutputMode) -> u8 {
    emit_error(error.code, &error.message, mode);
    exit_code(error.exit_class())
}

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_flags_tests;
