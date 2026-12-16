//! `octocode-lsp` — Language-server client, process pool, JSON-RPC transport,
//! server discovery, workspace root detection, managed binary verification,
//! and UTF-16 / syntax anchor resolution.
#![deny(clippy::print_stdout, clippy::print_stderr)]
#![cfg_attr(
    not(test),
    warn(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

mod bundled_tsgo;
pub mod clangd_database;
pub mod client;
pub(crate) mod clock;
mod commands;
pub mod config;
pub mod config_file;
pub mod family;
pub(crate) mod grammar;
pub mod managed;
mod module_path;
pub mod pool;
mod project_config;
pub mod resolver;
pub mod scip_run;
mod spawn_limits;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod transport;
pub mod types;
pub mod uri;
pub(crate) mod validation;
pub mod workspace;

pub use transport::{caller_wait_deadline, lookup_section, with_caller_deadline};

/// Largest source the LSP layer reads, synchronizes (`didOpen`), resolves
/// anchors in, or cuts snippets from. One bound for every path so they cannot
/// drift; sized for real monolithic sources (TypeScript's 3 MB checker.ts).
pub const MAX_LSP_SOURCE_BYTES: u64 = 8 * 1024 * 1024;
